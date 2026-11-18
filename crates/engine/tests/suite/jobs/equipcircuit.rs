//! Q6624 (test finding fix-equipment-circuit-not-routed): equipment that carries its circuit (a
//! rooftop condensing unit whose plan tag names its circuit) was never routed when no
//! connection device stood at it: the route list said "no device of this circuit is in the
//! model" although the unit had its circuit, and its drawn disconnect was not built either. A
//! piece of equipment with a circuit is a load: its disconnect (drawn, else built beside it by
//! rule `E-EQUIP-DISCONNECT`, NEC 440.14 / 430.102) is its connection, the circuit is routed to
//! it, then on to the unit's terminal box.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::bimlook::made_tag;
use cadaddy_engine::doc::Drawing;
use cadaddy_engine::doc::props;
use serde_json::{Value, json};

/// The made-up unit's circuit on panel QP, and the unit.
const CIRCUIT: &str = "QP-12,14";
const UNIT: &str = "CU-7";
/// The unit's plan box on the roof (sheet units, 12 a foot): 3 ft square.
const UNIT_MIN: [f64; 2] = [480.0, 240.0];
const UNIT_MAX: [f64; 2] = [516.0, 276.0];

/// How the unit carries its circuit.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Via {
    /// Its build record (the plan tag's circuit read into the equipment's properties).
    Record,
    /// Its element's properties, set after the build (a fill or an edit).
    Props,
    /// No circuit anywhere; its schedule row prints its electrical data (Q6702).
    ElectricalData,
    /// No circuit and no electrical data: no load.
    Neither,
}

/// What stands at the unit besides it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum AtUnit {
    Nothing,
    /// A disconnect drawn beside it with no circuit of its own.
    DrawnDisconnect,
    /// An equipment connection of its circuit, drawn at it.
    Connection,
}

/// A two-storey made-up building: panel QP on L1, a condensing unit on the roof carrying
/// circuit QP-12,14 (its circuit tag on the roof plan, the panel's schedule listing it), and a
/// receptacle on L1 on QP-1. Built and routed; `via` Props sets the unit's circuit after the
/// build and routes again.
fn building(via: Via, at_unit: AtUnit) -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    let mut unit = json!({"tag": UNIT, "kind": "condensing_unit", "level": "Roof", "min": UNIT_MIN, "max": UNIT_MAX, "height_ft": 3, "bottom_ft": 1, "title": "CONDENSING UNIT SCHEDULE"});
    match via {
        Via::Record => unit["properties"] = json!({"CIRCUIT": CIRCUIT, "PANEL": "QP"}),
        Via::ElectricalData => unit["properties"] = json!({"VOLTS/PH": "208/3", "MCA": "32", "MOCP": "40", "TONS": "5"}),
        Via::Neither => unit["properties"] = json!({"TONS": "5", "WEIGHT (LBS)": "400"}),
        Via::Props => {}
    }
    let row = |n: &str, d: &str, a: &str, p: u32| json!({"number": n, "description": d, "breaker": a, "poles": p, "protection": [], "source": "X-2"});
    let mut tags = vec![
        json!({"id": "device:L1:5.0,30.0", "kind": "receptacle", "level": "L1", "at_ft": [5.0, 30.0], "fields": {
            "symbol": {"value": "R-sym", "source": "plan"}, "sheet": {"value": "X-101", "source": "plan"}, "circuit": {"value": "QP-1", "source": "plan"}}}),
        json!({"id": "circuit:L1:X-101:QP-1", "kind": "circuit", "level": "L1", "at_ft": [4.0, 30.0], "fields": {
            "circuit": {"value": "QP-1", "source": "plan"}, "panel": {"value": "QP", "source": "plan"}}}),
        json!({"id": format!("circuit:Roof:X-301:{CIRCUIT}"), "kind": "circuit", "level": "Roof", "at_ft": [44.0, 21.0], "fields": {
            "circuit": {"value": CIRCUIT, "source": "plan"}, "panel": {"value": "QP", "source": "plan"}}}),
    ];
    match at_unit {
        AtUnit::Nothing => {}
        AtUnit::DrawnDisconnect => tags.push(json!({"id": "device:Roof:44.5,21.5", "kind": "disconnect", "level": "Roof", "at_ft": [44.5, 21.5], "fields": {
            "type": {"value": "DS", "source": "plan"}, "symbol": {"value": "DS-sym", "source": "plan"}, "sheet": {"value": "X-301", "source": "plan"}}})),
        AtUnit::Connection => tags.push(json!({"id": "device:Roof:41.5,21.5", "kind": "equipment_connection", "level": "Roof", "at_ft": [41.5, 21.5], "fields": {
            "type": {"value": UNIT, "source": "plan"}, "symbol": {"value": "EC-sym", "source": "plan"}, "sheet": {"value": "X-301", "source": "plan"},
            "circuit": {"value": CIRCUIT, "source": "plan"}}})),
    }
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]},
            {"name": "Roof", "elevation_ft": 12, "height_ft": 10, "ceiling_ft": 8, "base": [0, 0]}
        ],
        "tags": tags,
        "mep": {
            "equipment": [
                {"tag": "QP", "kind": "panel", "level": "L1", "min": [-24, 110], "max": [-4, 130], "height_ft": 4, "bottom_ft": 2},
                unit
            ],
            "panel_schedules": [{"panel": "QP", "source": "X-2", "circuits": [row("1", "RCPT", "20", 1), row("12", "CU-7", "30", 2)]}]
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({"route": true})).expect("build");
    if via == Via::Props {
        let h = unit_handle(&s);
        s.execute("bim.props.set", &json!({"handle": h, "key": "circuit", "value": CIRCUIT})).expect("circuit");
        s.execute("bim.props.set", &json!({"handle": h, "key": "panel", "value": "QP"})).expect("panel");
    }
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    s
}

fn unit_handle(s: &Session) -> String {
    let d = s.doc().expect("doc");
    d.model.iter().find(|e| made_tag(e, "tag") == Some(UNIT)).map(|e| e.handle.hex()).expect("the unit is built")
}

/// The model's devices on the unit's circuit: (handle, kind, placed by the rule, status tag,
/// basis tag, serves, plan centre).
fn circuit_devices(s: &Session) -> Vec<(String, String, bool, String, String, String, [f64; 2])> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("device"))
        .filter_map(|e| {
            let ps = props::read(&e.common.xdata);
            let text = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
            (text("circuit") == CIRCUIT).then(|| {
                let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
                let xs = || m.vertices.iter().map(|v| v.x);
                let ys = || m.vertices.iter().map(|v| v.y);
                let (x0, x1) = (xs().fold(f64::INFINITY, f64::min), xs().fold(f64::NEG_INFINITY, f64::max));
                let (y0, y1) = (ys().fold(f64::INFINITY, f64::min), ys().fold(f64::NEG_INFINITY, f64::max));
                Some((
                    e.handle.hex(),
                    text("kind"),
                    text("placed_by") == "E-EQUIP-DISCONNECT",
                    made_tag(e, "status").unwrap_or_default().to_string(),
                    made_tag(e, "basis").unwrap_or_default().to_string(),
                    text("serves"),
                    [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
                ))
            })?
        })
        .collect()
}

fn unrouted_circuits(s: &mut Session) -> Vec<String> {
    let u = s.execute("conduit.route", &json!({"section": "unrouted"})).expect("unrouted");
    u["unrouted"].as_array().into_iter().flatten().filter_map(|x| x["circuit"].as_str().map(str::to_string)).collect()
}

fn conduit_on_circuit(s: &mut Session) -> u64 {
    let found = s.execute("bim.props.find", &json!({"kind": "conduit", "where": {"circuit": CIRCUIT}, "limit": 500})).expect("find");
    found["count"].as_u64().unwrap_or(0)
}

/// How far a plan point is from the unit's box (0 inside it), sheet units.
fn gap_to_unit(p: [f64; 2]) -> f64 {
    let dx = (UNIT_MIN[0] - p[0]).max(p[0] - UNIT_MAX[0]).max(0.0);
    let dy = (UNIT_MIN[1] - p[1]).max(p[1] - UNIT_MAX[1]).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

#[test]
fn equipment_carrying_its_circuit_gets_a_disconnect_and_is_routed() {
    for via in [Via::Record, Via::Props] {
        let mut s = building(via, AtUnit::Nothing);
        let unrouted = unrouted_circuits(&mut s);
        assert!(!unrouted.iter().any(|c| c == CIRCUIT), "{via:?}: the unit's circuit is routed, not listed: {unrouted:?}");
        let devs = circuit_devices(&s);
        assert_eq!(devs.len(), 1, "{via:?}: one connection on the unit's circuit: {devs:?}");
        let (_, kind, placed, status, basis, serves, at) = &devs[0];
        assert_eq!((kind.as_str(), *placed, serves.as_str()), ("disconnect", true, UNIT), "{via:?}: {devs:?}");
        // Never passed off as drawn: inferred, the rule's basis on it.
        assert_eq!(status, "inferred", "{via:?}: {devs:?}");
        assert!(basis.contains("E-EQUIP-DISCONNECT") && basis.contains("440.14"), "{via:?}: {basis}");
        // Beside the housing, within sight (a couple of feet off it), not inside it.
        let gap = gap_to_unit(*at);
        assert!(gap > 0.0 && gap <= 3.0 * 12.0, "{via:?}: the disconnect stands beside the unit: {gap} in off it at {at:?}");
        assert!(conduit_on_circuit(&mut s) > 0, "{via:?}: the unit's circuit has raceway");
        // The circuit goes on from the disconnect to the unit's terminal box.
        let report = s.execute("conduit.route", &json!({})).expect("report");
        let whips = report["equipment_whips"]["items"].as_array().cloned().unwrap_or_default();
        assert!(whips.iter().any(|w| w["equipment"] == json!(UNIT) && w["circuit"] == json!(CIRCUIT)), "{via:?}: {:#}", report["equipment_whips"]);
        // Routed again: the same one disconnect (the earlier pass's goes first).
        s.execute("conduit.reroute", &json!({})).expect("reroute");
        let again = circuit_devices(&s);
        assert_eq!(again.len(), 1, "{via:?}: still one connection after routing again: {again:?}");
        assert!(!unrouted_circuits(&mut s).iter().any(|c| c == CIRCUIT), "{via:?}");
    }
}

#[test]
fn a_drawn_disconnect_beside_the_equipment_takes_its_circuit() {
    let mut s = building(Via::Record, AtUnit::DrawnDisconnect);
    let devs = circuit_devices(&s);
    assert_eq!(devs.len(), 1, "the drawn disconnect is the unit's connection, no other built: {devs:?}");
    let (_, kind, placed, status, _, serves, _) = &devs[0];
    assert_eq!((kind.as_str(), *placed, serves.as_str()), ("disconnect", false, UNIT), "{devs:?}");
    assert_ne!(status, "inferred", "the drawn disconnect stays drawn: {devs:?}");
    assert!(!unrouted_circuits(&mut s).iter().any(|c| c == CIRCUIT));
    assert!(conduit_on_circuit(&mut s) > 0);
}

#[test]
fn equipment_with_a_connection_of_its_circuit_at_it_gets_nothing_more() {
    let mut s = building(Via::Record, AtUnit::Connection);
    let devs = circuit_devices(&s);
    assert_eq!(devs.len(), 1, "the drawn connection only: {devs:?}");
    assert!(!devs[0].2, "no disconnect built where a connection of its circuit stands: {devs:?}");
    assert!(!unrouted_circuits(&mut s).iter().any(|c| c == CIRCUIT));
    let r: Value = s.execute("conduit.reroute", &json!({})).expect("reroute");
    assert_eq!(r["equipment_connections"]["connected"], json!(1), "{:#}", r["equipment_connections"]);
}

/// Q6702: a unit whose schedule row gives its electrical data (volts, MCA, MOCP) is a load even
/// when no document names its circuit: it gets its connection beside its housing (a disconnect
/// for a condensing unit), inferred, the rule's basis on it, its circuit left unnamed (never
/// made up); a unit with no electrical data and no circuit gets none.
#[test]
fn a_unit_with_electrical_data_and_no_circuit_gets_its_connection() {
    let serving = |s: &Session| -> Vec<(String, bool, String, String)> {
        let d = s.doc().expect("doc");
        d.model
            .iter()
            .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("device"))
            .filter_map(|e| {
                let ps = props::read(&e.common.xdata);
                let text = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
                (text("serves") == UNIT).then(|| {
                    (text("kind"), text("placed_by") == "E-EQUIP-DISCONNECT", text("circuit"), made_tag(e, "status").unwrap_or_default().to_string())
                })
            })
            .collect()
    };
    let mut s = building(Via::ElectricalData, AtUnit::Nothing);
    let r: Value = s.execute("conduit.reroute", &json!({})).expect("reroute");
    let ec = &r["equipment_connections"];
    assert_eq!((ec["built"].clone(), ec["built_no_circuit"].clone()), (json!(1), json!(1)), "{ec:#}");
    let devs = serving(&s);
    assert_eq!(devs, [("disconnect".to_string(), true, String::new(), "inferred".to_string())], "{ec:#}");
    let basis = ec["built_list"][0]["basis"].as_str().unwrap_or_default();
    assert!(basis.contains("E-EQUIP-DISCONNECT") && basis.contains("no document names its circuit"), "{basis}");
    let s = building(Via::Neither, AtUnit::Nothing);
    assert!(serving(&s).is_empty(), "no electrical data, no circuit: no connection");
}

/// Q6763 (test finding fix-factory-disconnect-duplicated): a made-up roof with panel QP on L1
/// and the units given (each a record), the roof plan's circuit tag by the first, the panel's
/// schedule listing the circuit; `more` changes the spec before it is built. Built and routed.
fn roof_job(units: Vec<Value>, more_tags: Vec<Value>, more: impl FnOnce(&mut Value)) -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    let row = |n: &str, d: &str, a: &str, p: u32| json!({"number": n, "description": d, "breaker": a, "poles": p, "protection": [], "source": "X-2"});
    let mut tags = vec![
        json!({"id": "device:L1:5.0,30.0", "kind": "receptacle", "level": "L1", "at_ft": [5.0, 30.0], "fields": {
            "symbol": {"value": "R-sym", "source": "plan"}, "sheet": {"value": "X-101", "source": "plan"}, "circuit": {"value": "QP-1", "source": "plan"}}}),
        json!({"id": format!("circuit:Roof:X-301:{CIRCUIT}"), "kind": "circuit", "level": "Roof", "at_ft": [44.0, 21.0], "fields": {
            "circuit": {"value": CIRCUIT, "source": "plan"}, "panel": {"value": "QP", "source": "plan"}, "sheet": {"value": "X-301", "source": "plan"}}}),
    ];
    tags.extend(more_tags);
    let mut equipment =
        vec![json!({"tag": "QP", "kind": "panel", "level": "L1", "min": [-24, 110], "max": [-4, 130], "height_ft": 4, "bottom_ft": 2})];
    equipment.extend(units);
    let mut spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]},
            {"name": "Roof", "elevation_ft": 12, "height_ft": 10, "ceiling_ft": 8, "base": [0, 0]}
        ],
        "tags": tags,
        "mep": {
            "equipment": equipment,
            "panel_schedules": [{"panel": "QP", "source": "X-2", "circuits": [row("1", "RCPT", "20", 1), row("12", "ROOF UNIT", "30", 2)]}]
        }
    });
    more(&mut spec);
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({"route": true})).expect("build");
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    s
}

/// A roof unit's record: its tag, kind, schedule, box (sheet units) and schedule columns (its
/// circuit QP-12,14 with them).
fn roof_unit(tag: &str, kind: &str, title: &str, min: [f64; 2], max: [f64; 2], columns: Value) -> Value {
    let mut props = json!({"CIRCUIT": CIRCUIT, "PANEL": "QP"});
    if let (Some(p), Some(c)) = (props.as_object_mut(), columns.as_object()) {
        for (k, v) in c {
            p.insert(k.clone(), v.clone());
        }
    }
    json!({"tag": tag, "kind": kind, "level": "Roof", "min": min, "max": max, "height_ft": 3, "bottom_ft": 1, "title": title, "properties": props})
}

/// The devices of the unit's circuit or serving `tag`: (kind, placed by the rule, status,
/// `disconnect` property, basis tag, circuit).
fn connections_of(s: &Session, tag: &str) -> Vec<(String, bool, String, String, String, String)> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("device"))
        .filter_map(|e| {
            let ps = props::read(&e.common.xdata);
            let text = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
            (text("circuit") == CIRCUIT || text("serves") == tag).then(|| {
                (
                    text("kind"),
                    text("placed_by") == "E-EQUIP-DISCONNECT",
                    made_tag(e, "status").unwrap_or_default().to_string(),
                    text("disconnect"),
                    made_tag(e, "basis").unwrap_or_default().to_string(),
                    text("circuit"),
                )
            })
        })
        .collect()
}

const INTEGRAL: &str = "integral with the unit (factory or unit mounted)";

/// A unit whose documents say its disconnect comes with it (a plan keynote by its tag read into
/// its record, its schedule row's remarks, a keynote on the plan tag at it, its panel schedule
/// line, its submittal) gets its equipment connection only, the disconnect stored as integral
/// with the document that says so; no separate safety switch beside it. A note that says the
/// disconnect is field installed, not factory mounted, still gets the rule's disconnect.
#[test]
fn a_unit_whose_documents_say_its_disconnect_is_integral_gets_no_field_disconnect() {
    let (lo, hi) = (UNIT_MIN, UNIT_MAX);
    type More = Box<dyn FnOnce(&mut Value)>;
    let keynote = "X-301 keynote 3: PROVIDE POWER TO FACTORY MOUNTED DISCONNECT SWITCH";
    let cases: Vec<(&str, Value, Vec<Value>, More, &str)> = vec![
        (
            "plan keynote in its record",
            roof_unit("EF-9", "exhaust_fan", "FAN SCHEDULE", lo, hi, json!({"PLAN KEYNOTE": keynote})),
            vec![],
            Box::new(|_| {}),
            "FACTORY MOUNTED",
        ),
        (
            "schedule remarks",
            roof_unit("DOAS-2", "outdoor_air_unit", "OUTDOOR AIR UNIT SCHEDULE", lo, hi, json!({"REMARKS": "UNIT-MOUNTED DISCONNECT, SEE SPEC"})),
            vec![],
            Box::new(|_| {}),
            "UNIT-MOUNTED",
        ),
        (
            "keynote on the plan tag by it",
            roof_unit("EF-9", "exhaust_fan", "FAN SCHEDULE", lo, hi, json!({})),
            vec![json!({"id": "device:Roof:40.0,19.0", "kind": "equipment_tag", "level": "Roof", "at_ft": [40.0, 19.0], "fields": {
                "keynote": {"value": "X-301 keynote 7: CONNECT TO FACTORY-MOUNTED DISCONNECT", "source": "note"}, "sheet": {"value": "X-301", "source": "plan"}}})],
            Box::new(|_| {}),
            "keynote 7",
        ),
        (
            "panel schedule line",
            roof_unit("EF-9", "exhaust_fan", "FAN SCHEDULE", lo, hi, json!({})),
            vec![],
            Box::new(|sp: &mut Value| {
                sp["mep"]["panel_schedules"][0]["circuits"][1]["description"] = json!("EF-9 W/ INTEGRAL DISCONNECT");
            }),
            "panel QP circuit 12",
        ),
        (
            "submittal",
            roof_unit("CU-7", "condensing_unit", "CONDENSING UNIT SCHEDULE", lo, hi, json!({})),
            vec![],
            Box::new(|sp: &mut Value| {
                sp["mep"]["equipment_electrical"] =
                    json!([{"tag": "CU-7", "description": "CONDENSING UNIT", "unit_disconnect": true, "source": "Sample Submittal.pdf p.2"}]);
            }),
            "Sample Submittal.pdf",
        ),
    ];
    for (case, unit, more_tags, more, said) in cases {
        let tag = unit["tag"].as_str().unwrap_or_default().to_string();
        let mut s = roof_job(vec![unit], more_tags, more);
        let r: Value = s.execute("conduit.reroute", &json!({})).expect("reroute");
        let ec = &r["equipment_connections"];
        let devs = connections_of(&s, &tag);
        assert_eq!(devs.len(), 1, "{case}: one connection, no field disconnect beside it: {devs:?} {ec:#}");
        let (kind, placed, status, disconnect, basis, circuit) = &devs[0];
        assert_eq!((kind.as_str(), *placed, status.as_str()), ("equipment_connection", true, "inferred"), "{case}: {devs:?}");
        assert_eq!(disconnect, INTEGRAL, "{case}: the disconnect is stored as the unit's own: {devs:?}");
        assert!(basis.contains("E-EQUIP-DISCONNECT"), "{case}: {basis}");
        let said_by = ec["integral_list"][0]["said_by"].as_str().unwrap_or_default();
        assert!(said_by.contains(said), "{case}: the document that says so: {ec:#}");
        let why = ec["built_list"][0]["basis"].as_str().unwrap_or_default();
        assert!(why.contains(said) && why.contains("no field disconnect"), "{case}: the document that says so is its basis: {why}");
        assert_eq!(circuit, CIRCUIT, "{case}");
        assert_eq!(ec["integral_disconnect"], json!(1), "{case}: {ec:#}");
        assert_eq!(ec["built_by_kind"]["disconnect"], Value::Null, "{case}: {ec:#}");
        assert!(!unrouted_circuits(&mut s).iter().any(|c| c == CIRCUIT), "{case}: the circuit still routes to the connection");
    }
    // Field installed, not factory mounted: the rule's disconnect.
    let unit = roof_unit("EF-9", "exhaust_fan", "FAN SCHEDULE", lo, hi, json!({"REMARKS": "DISCONNECT FIELD INSTALLED, NOT FACTORY MOUNTED"}));
    let s = roof_job(vec![unit], vec![], |_| {});
    let devs = connections_of(&s, "EF-9");
    assert_eq!(devs.len(), 1, "{devs:?}");
    assert_eq!((devs[0].0.as_str(), devs[0].3.as_str()), ("disconnect", ""), "a field disconnect where the note says not factory mounted: {devs:?}");
}

/// A connection the plan draws beside the unit with no circuit of its own (only the connection
/// drawn) takes the unit's circuit: no disconnect is built beside it as well.
#[test]
fn a_connection_drawn_beside_the_unit_with_no_circuit_takes_its_circuit() {
    let unit = roof_unit(UNIT, "condensing_unit", "CONDENSING UNIT SCHEDULE", UNIT_MIN, UNIT_MAX, json!({}));
    let drawn = json!({"id": "device:Roof:38.0,21.5", "kind": "equipment_connection", "level": "Roof", "at_ft": [38.0, 21.5], "fields": {
        "type": {"value": "EC", "source": "plan"}, "symbol": {"value": "EC-sym", "source": "plan"}, "sheet": {"value": "X-301", "source": "plan"}}});
    let mut s = roof_job(vec![unit], vec![drawn], |_| {});
    let devs = connections_of(&s, UNIT);
    assert_eq!(devs.len(), 1, "the drawn connection only: {devs:?}");
    assert_eq!((devs[0].0.as_str(), devs[0].1, devs[0].5.as_str()), ("equipment_connection", false, CIRCUIT), "{devs:?}");
    assert_ne!(devs[0].2, "inferred", "it stays drawn: {devs:?}");
    assert!(!unrouted_circuits(&mut s).iter().any(|c| c == CIRCUIT));
}

/// A device that names the unit it serves is its connection, even where it stands farther off
/// than a drawn connection is looked for: none is built beside the unit.
#[test]
fn a_device_naming_the_unit_it_serves_is_its_connection() {
    let unit = roof_unit(UNIT, "condensing_unit", "CONDENSING UNIT SCHEDULE", UNIT_MIN, UNIT_MAX, json!({}));
    let named = json!({"id": "device:Roof:70.0,21.5", "kind": "disconnect", "level": "Roof", "at_ft": [70.0, 21.5], "fields": {
        "type": {"value": "DS", "source": "plan"}, "symbol": {"value": "DS-sym", "source": "plan"}, "sheet": {"value": "X-301", "source": "plan"},
        "equipment": {"value": UNIT, "source": "plan"}}});
    let s = roof_job(vec![unit], vec![named], |_| {});
    let devs = connections_of(&s, UNIT);
    assert_eq!(devs.len(), 1, "the named disconnect only: {devs:?}");
    assert_eq!((devs[0].0.as_str(), devs[0].1, devs[0].5.as_str()), ("disconnect", false, CIRCUIT), "{devs:?}");
}

/// The same unit read from two sheets (an electrical detail's copy a foot off the mechanical
/// plan's) gets one connection; units of one tag far apart (a typical unit) each get theirs.
#[test]
fn the_same_unit_read_from_two_sheets_gets_one_connection() {
    let a = roof_unit(UNIT, "condensing_unit", "CONDENSING UNIT SCHEDULE", UNIT_MIN, UNIT_MAX, json!({}));
    let b = roof_unit(UNIT, "condensing_unit", "CONDENSING UNIT SCHEDULE", [528.0, 240.0], [564.0, 276.0], json!({}));
    let mut s = roof_job(vec![a, b], vec![], |_| {});
    let r: Value = s.execute("conduit.reroute", &json!({})).expect("reroute");
    let ec = &r["equipment_connections"];
    let devs = connections_of(&s, UNIT);
    assert_eq!(devs.len(), 1, "one connection for the one unit: {devs:?} {ec:#}");
    assert_eq!(ec["same_unit_twice"], json!(1), "{ec:#}");
    // 40 ft apart: two units.
    let a = roof_unit(UNIT, "condensing_unit", "CONDENSING UNIT SCHEDULE", UNIT_MIN, UNIT_MAX, json!({}));
    let far = roof_unit(UNIT, "condensing_unit", "CONDENSING UNIT SCHEDULE", [1032.0, 240.0], [1068.0, 276.0], json!({}));
    let s = roof_job(vec![a, far], vec![], |_| {});
    assert_eq!(connections_of(&s, UNIT).len(), 2, "two units of one tag far apart: two connections");
}
