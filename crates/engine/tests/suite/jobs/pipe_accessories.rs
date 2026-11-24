//! Q6868: the specified pipe and duct insulation, pipe hangers and riser clamps are built. Each
//! pipe of a scheduled service is insulated over its whole length at the schedule's thickness for
//! its size (its outside diameter plus twice the thickness), the pipe carrying the layer; hangers
//! stand along each straight piece at the table's spacing for its material and size, one near each
//! end; a riser clamp holds a vertical pipe at each floor it passes and between floors at the
//! vertical spacing; a concealed supply duct is wrapped, a return duct the schedule doesn't name
//! is not. Where the documents are silent the code's table is used, marked inferred.

use cadaddy_engine::Session;
use cadaddy_engine::doc::Drawing;
use serde_json::{Value, json};

/// A made-up specification: insulation schedule, duct schedule and the water piping's hangers.
const SPEC: &str = "SECTION 220719 - PLUMBING PIPING INSULATION
3.4 INDOOR PIPING INSULATION SCHEDULE
A. Domestic Cold Water:
1. Insulation shall be one of the following:
a. Mineral-Fiber: 1 inch thick.
b. Flexible Elastomeric: 3/4 inch thick.
B. Domestic Hot and Recirculated Hot Water:
1. NPS 1 and Smaller: Insulation shall be the following:
a. 1/2 inch thick.
2. NPS 1-1/4 and Larger: Insulation shall be the following:
a. 1-1/2 inches (38 mm) thick.
END OF SECTION 220719
SECTION 230713 - DUCT INSULATION
3.2 INDOOR DUCT INSULATION SCHEDULE
A. Concealed supply-air duct insulation shall be the following:
1. Mineral-Fiber Blanket: 2 inches thick.
END OF SECTION 230713
SECTION 221116 - DOMESTIC WATER PIPING
3.1 PIPING APPLICATIONS
A. Aboveground domestic water piping shall be one of the following:
1. Hard copper tube, Type L.
3.2 HANGER INSTALLATION
A. Support vertical piping and tubing at base and at each floor.
B. Install hangers for copper tubing with the following maximum horizontal spacing and minimum rod diameters:
1. NPS 1 and NPS 1-1/4: 66 inches with 3/8-inch rod.
2. NPS 1-1/2 and NPS 2: 8 feet with 3/8-inch rod.
C. Install supports for vertical copper tubing every 9 feet.
END OF SECTION 221116
";

/// Three storeys 10' apart. Level 1: a 1\" cold water main with a corner (40' + 20'), a 1-1/2\" hot
/// water main (40'), a 3\" sanitary main (40', no schedule), a supply and a return duct (40' each,
/// over the ceiling), and a 1\" cold water riser from the slab to 25' (it passes Levels 2 and 3).
fn building(spec_text: Option<&str>) -> (Session, Value) {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]},
            {"name": "L2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]},
            {"name": "L3", "elevation_ft": 20, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}
        ],
        "mep": {
            "systems": [
                {"name": "DCW", "layer": "P-DCW", "kind": "pipe", "size_in": [1, 0], "bottom_ft": 9.5},
                {"name": "DHW", "layer": "P-DHW", "kind": "pipe", "size_in": [1.5, 0], "bottom_ft": 9.5},
                {"name": "SAN", "layer": "P-SAN", "kind": "pipe", "size_in": [3, 0], "bottom_ft": 9.5},
                {"name": "SA", "layer": "M-SUPP", "kind": "duct", "duct_type": "supply", "size_in": [12, 10], "bottom_ft": 9.3},
                {"name": "RA", "layer": "M-RETN", "kind": "duct", "duct_type": "return", "size_in": [12, 10], "bottom_ft": 9.3}
            ],
            "runs": [
                {"system": "DCW", "level": "L1", "points": [[0, 0], [480, 0], [480, 240]], "size_in": [1, 0], "bottoms_ft": [9.5, 9.5], "size_source": "tag", "height_source": "tag"},
                {"system": "DHW", "level": "L1", "points": [[0, 60], [480, 60]], "size_in": [1.5, 0], "bottoms_ft": [9.5], "size_source": "tag", "height_source": "tag"},
                {"system": "SAN", "level": "L1", "points": [[0, 120], [480, 120]], "size_in": [3, 0], "bottoms_ft": [9.5], "size_source": "tag", "height_source": "tag"},
                {"system": "SA", "level": "L1", "points": [[0, 300], [480, 300]], "size_in": [12, 10], "bottoms_ft": [9.3], "size_source": "tag", "height_source": "tag"},
                {"system": "RA", "level": "L1", "points": [[0, 360], [480, 360]], "size_in": [12, 10], "bottoms_ft": [9.3], "size_source": "tag", "height_source": "tag"},
                {"system": "DCW", "level": "L1", "points": [[700, 0]], "size_in": [1, 0], "bottoms_ft": [0], "top_ft": 25, "size_source": "tag", "height_source": "tag"}
            ]
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    if let Some(t) = spec_text {
        let read = s.execute("pipes.accessories.read", &json!({"text": t})).expect("read");
        assert!(read["stored"].as_bool().unwrap_or(false), "{read}");
    }
    let built = s.execute("model.build", &json!({"route": false})).expect("build");
    (s, built)
}

fn count(s: &mut Session, kind: &str, system: Option<&str>) -> (u64, f64) {
    let mut p = json!({"kind": kind});
    if let Some(sy) = system {
        p["system"] = json!(sy);
    }
    let c = s.execute("bim.count", &p).expect("count");
    (c["count"].as_u64().unwrap_or(0), c["length_ft"].as_f64().unwrap_or(0.0))
}

/// The properties of the elements whose `atom` is `kind`.
fn pieces(s: &mut Session, kind: &str) -> Vec<Value> {
    let found = s.execute("bim.props.find", &json!({"where": {"atom": kind}, "limit": 500})).expect("find");
    let handles = found["handles"].clone();
    let got = s.execute("bim.props.get", &json!({"handles": handles})).expect("props");
    got["elements"].as_array().cloned().unwrap_or_default()
}

/// A property's value as a number.
fn num(e: &Value, key: &str) -> Option<f64> {
    let v = &e["props"][key]["value"];
    v.as_f64().or_else(|| v.as_str().and_then(|t| t.parse().ok()))
}

#[test]
fn the_scheduled_pipes_and_ducts_are_insulated_hung_and_clamped_from_the_specifications() {
    let (mut s, built) = building(Some(SPEC));
    let acc = &built["pipeAccessories"];
    assert!(acc.is_object(), "the build reports its accessories: {built}");
    // Insulation: every foot of the scheduled services' pipe, none on the unscheduled sanitary.
    let ins = &acc["insulation"];
    let cold = &ins["by_service"]["cold"];
    let hot = &ins["by_service"]["hot"];
    assert!((cold["pipe_ft"].as_f64().unwrap_or(0.0) - 85.0).abs() < 0.6, "60' main + 25' riser: {ins}");
    assert!((cold["insulated_ft"].as_f64().unwrap_or(0.0) - cold["pipe_ft"].as_f64().unwrap_or(-1.0)).abs() < 0.01, "{ins}");
    assert!((hot["insulated_ft"].as_f64().unwrap_or(0.0) - 40.0).abs() < 0.6, "{ins}");
    assert_eq!(cold["thickness_in"].as_f64(), Some(1.0), "cold water: the first material listed, 1\": {ins}");
    assert_eq!(hot["thickness_in"].as_f64(), Some(1.5), "1-1/2\" hot water is NPS 1-1/4 and larger: {ins}");
    assert!(ins["by_service"]["sanitary"]["insulated_ft"].as_f64().unwrap_or(0.0) == 0.0, "{ins}");
    let (n_ins, ft_ins) = count(&mut s, "pipe_insulation", None);
    assert!(n_ins >= 3, "a piece per pipe piece: {n_ins}");
    assert!((ft_ins - 125.0).abs() < 1.0, "insulated length = the scheduled pipe length (85 + 40): {ft_ins}");
    // The pipe it is on: OD + 2 x thickness, carried as a layer of the pipe.
    let p = pieces(&mut s, "pipe_insulation");
    let od: Vec<f64> = p.iter().filter_map(|e| num(e, "od_in")).collect();
    assert!(od.iter().any(|v| (v - 3.13).abs() < 0.011), "1\" copper (1.125 OD) + 2 x 1\": {od:?} {p:?}");
    let host = p.iter().find_map(|e| e["props"]["host"]["value"].as_str().map(str::to_string)).expect("a host");
    let pipe = s.execute("bim.props.get", &json!({"handle": host})).expect("pipe");
    assert!(
        pipe["elements"][0]["props"]["insulation"]["value"].as_str().is_some_and(|v| v.contains("insulation")),
        "the pipe carries its layer: {pipe}"
    );
    // Ducts: the concealed supply wrapped 2", the return not (the schedule names supply air).
    let (n_duct, ft_duct) = count(&mut s, "duct_insulation", None);
    assert_eq!(n_duct, 1, "the supply duct only");
    assert!((ft_duct - 40.0).abs() < 0.6, "{ft_duct}");
    assert_eq!(ins["ducts_by_type"]["return"]["insulated_ft"].as_f64(), Some(0.0), "{ins}");
    // Hangers: 1" copper at 5.5' (40' leg: 8, 20' leg: 5), 1-1/2" copper at 8' (6), 3" sanitary at
    // the code's 4' for PVC (11, inferred); none on the riser.
    let (cw, _) = count(&mut s, "pipe_hanger", Some("DCW"));
    let (hw, _) = count(&mut s, "pipe_hanger", Some("DHW"));
    let (san, _) = count(&mut s, "pipe_hanger", Some("SAN"));
    assert_eq!((cw, hw, san), (13, 6, 11), "{}", acc["hangers"]);
    assert!(acc["hangers"]["rod_ft"].as_f64().unwrap_or(0.0) > 0.0, "rods up to the floor above: {}", acc["hangers"]);
    // Riser clamps: at its base on Level 1, at Levels 2 and 3, and one between each pair of floors
    // 10' apart (copper vertical every 9').
    let (clamps, _) = count(&mut s, "riser_clamp", Some("DCW"));
    assert_eq!(clamps, 5, "{acc}");
    assert_eq!(acc["riserClampsBetweenFloors"].as_u64(), Some(2), "{acc}");
}

#[test]
fn with_no_specification_the_code_insulates_hot_water_and_sets_the_hanger_spacing() {
    let (mut s, built) = building(None);
    let acc = &built["pipeAccessories"];
    assert_eq!(acc["from_documents"].as_bool(), Some(false), "{acc}");
    let ins = &acc["insulation"];
    // Service hot water is insulated by code (1"); cold water and ducts no document schedules are not.
    assert_eq!(ins["by_service"]["hot"]["thickness_in"].as_f64(), Some(1.0), "{ins}");
    assert!(ins["by_service"]["cold"]["insulated_ft"].as_f64().unwrap_or(-1.0) == 0.0, "{ins}");
    assert_eq!(count(&mut s, "duct_insulation", None).0, 0);
    // Hangers at the code's spacing: 1" copper 6' (40': 8, 20': 5), 1-1/2" copper 10' (5), 3" PVC 4' (11).
    let (cw, _) = count(&mut s, "pipe_hanger", Some("DCW"));
    let (hw, _) = count(&mut s, "pipe_hanger", Some("DHW"));
    let (san, _) = count(&mut s, "pipe_hanger", Some("SAN"));
    assert_eq!((cw, hw, san), (12, 5, 11), "{}", acc["hangers"]);
    // Clamps at its base and each floor passed, none between at copper's 10' (floors 10' apart).
    assert_eq!(count(&mut s, "riser_clamp", Some("DCW")).0, 3, "{acc}");
    assert!(acc["notes"].as_array().is_some_and(|n| !n.is_empty()), "says it used the code's values: {acc}");
}

#[test]
fn a_stack_drawn_on_each_storeys_own_plan_is_clamped_at_each_floor() {
    // Three storeys' plans side by side (each at its own origin), a 4" sanitary stack drawn on each
    // storey's plan floor to floor at the same place in the building, and a 3' drop in a wall.
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    let mut levels = Vec::new();
    let mut runs = Vec::new();
    for (i, name) in ["L1", "L2", "L3"].into_iter().enumerate() {
        let ox = 3000.0 * i as f64;
        levels.push(json!({"name": name, "elevation_ft": 10 * i, "height_ft": 10, "ceiling_ft": 9, "base": [ox, 0],
            "region": [ox - 100.0, -100, ox + 1000.0, 1000]}));
        runs.push(json!({"system": "SAN", "level": name, "points": [[ox + 700.0, 40]], "size_in": [4, 0], "bottoms_ft": [0], "top_ft": 10,
            "size_source": "tag", "height_source": "stack through the storey"}));
    }
    runs.push(json!({"system": "SAN", "level": "L1", "points": [[200, 40]], "size_in": [2, 0], "bottoms_ft": [0], "top_ft": 3,
        "size_source": "tag", "height_source": "tag"}));
    let spec = json!({
        "version": 1, "units_per_foot": 12, "levels": levels,
        "mep": {"systems": [{"name": "SAN", "layer": "P-SAN", "kind": "pipe", "size_in": [4, 0], "bottom_ft": 0}], "runs": runs}
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    let built = s.execute("model.build", &json!({"route": false})).expect("build");
    let acc = &built["pipeAccessories"];
    // At its base on Level 1 and where it passes Levels 2 and 3; PVC's 10' vertical spacing needs
    // none between; the drop takes none; no hangers on a vertical pipe.
    let c = s.execute("bim.count", &json!({"kind": "riser_clamp", "system": "SAN", "group_by": "level"})).expect("count");
    assert_eq!(c["count"].as_u64(), Some(3), "{acc} {c}");
    let by_level: Vec<(String, u64)> = c["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| (r["level"].as_str().unwrap_or_default().to_string(), r["count"].as_u64().unwrap_or(0)))
        .collect();
    assert_eq!(by_level, vec![("L1".to_string(), 1), ("L2".to_string(), 1), ("L3".to_string(), 1)], "each on its storey's piece: {c}");
    assert_eq!(count(&mut s, "pipe_hanger", Some("SAN")).0, 0, "{acc}");
}
