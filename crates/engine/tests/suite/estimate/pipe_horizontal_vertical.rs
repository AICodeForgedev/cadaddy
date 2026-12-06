//! Q6964: a plan-measured pipe check compares horizontal pipe, but a system's takeoff total also
//! holds its vertical pieces (fixture legs, risers). The takeoff reports each pipe system's feet
//! as drawn, inferred horizontal and vertical, the three summing to the system's total on the
//! takeoff's lines; the same figures are on `mep.qty`'s rows, the BOM's pipe lines (as properties
//! of the line) and in the log. Nothing built changes. Made-up model.

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn spec() -> Value {
    json!({
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-1000, -1000, 1000, 1000]}
        ],
        "mep": {
            "systems": [
                {"name": "CW", "layer": "P-DOMW-CW", "kind": "pipe", "size_in": [1, 0], "bottom_ft": 9},
                {"name": "SAN", "layer": "P-SANR", "kind": "pipe", "size_in": [3, 0], "bottom_ft": 1}
            ],
            "runs": [
                // Cold water the plan draws: 20 ft across.
                {"system": "CW", "level": "L1", "points": [[0, 0], [240, 0]], "size_in": [1, 0], "bottoms_ft": [9]},
                // A fixture's arm no plan draws: 3 ft across, inferred.
                {"system": "CW", "level": "L1", "points": [[240, 0], [240, 36]], "size_in": [1, 0], "bottoms_ft": [9],
                 "made": "inferred", "basis": "fixture arm (test rule)"},
                // Its leg down to the supply stop: 7.25 ft standing up, inferred.
                {"system": "CW", "level": "L1", "points": [[240, 36]], "size_in": [1, 0], "bottoms_ft": [1.75], "top_ft": 9,
                 "made": "inferred", "basis": "fixture leg (test rule)"},
                // Waste the plan draws: 10 ft across and a drawn riser 9 ft up.
                {"system": "SAN", "level": "L1", "points": [[0, 120], [120, 120]], "size_in": [3, 0], "bottoms_ft": [1]},
                {"system": "SAN", "level": "L1", "points": [[120, 120]], "size_in": [3, 0], "bottoms_ft": [1], "top_ft": 10}
            ]
        }
    })
}

fn session(build: bool) -> Session {
    let mut s = Session::new();
    s.execute("bspec.set", &json!({"replace": true, "spec": spec()})).expect("spec");
    if build {
        s.execute("model.build", &json!({})).expect("build");
    }
    s
}

fn near(got: f64, want: f64) -> bool {
    (got - want).abs() <= 0.02 + want.abs() * 0.01
}

fn f(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or_else(|| panic!("{k} missing in {v}"))
}

/// Each system's pipe feet on the takeoff's lines (what the takeoff file sums to).
fn line_total(t: &Value, system: &str) -> f64 {
    t["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .filter(|l| l["category"] == "pipe" && l["unit"] == "ft")
        // Built, a line's system is its elements'; of the spec, its item names it.
        .filter(|l| l["system"] == system || l["system"] == "pipe" && l["item"].as_str().is_some_and(|i| i.starts_with(&format!("{system} "))))
        .map(|l| f(l, "qty"))
        .sum()
}

/// The split's three parts sum to the system's total on the lines, and horizontal is drawn plus
/// inferred horizontal.
fn check_parts(split: &Value, total: f64) {
    let parts = f(split, "drawn_ft") + f(split, "inferred_horizontal_ft") + f(split, "vertical_ft");
    assert!((parts - total).abs() < 0.0015, "parts {parts} vs total {total}: {split}");
    assert!((f(split, "total_ft") - total).abs() < 0.0015, "{split}");
    assert!((f(split, "horizontal_ft") - f(split, "drawn_ft") - f(split, "inferred_horizontal_ft")).abs() < 0.0015, "{split}");
}

fn check(build: bool) {
    let mut s = session(build);
    let t = s.execute("bim.takeoff", &json!({"group_by": "level", "keep": false})).expect("takeoff");
    let by = &t["totals"]["pipe_by_system"];
    let (cw, san) = (&by["CW"], &by["SAN"]);
    assert!(cw.is_object() && san.is_object(), "built {build}: {by}");
    check_parts(cw, line_total(&t, "CW"));
    check_parts(san, line_total(&t, "SAN"));
    // Cold water: 20 ft drawn, a 3 ft arm and a 7.25 ft leg inferred.
    assert!(near(f(cw, "drawn_ft"), 20.0), "built {build}: {cw}");
    assert!(near(f(cw, "inferred_horizontal_ft"), 3.0), "built {build}: {cw}");
    assert!(near(f(cw, "vertical_ft"), 7.25), "built {build}: {cw}");
    assert!(near(f(cw, "drawn_vertical_ft"), 0.0), "built {build}: {cw}");
    assert!(near(f(cw, "horizontal_ft"), 23.0), "built {build}: {cw}");
    // Waste: all drawn, 10 ft across and a 9 ft riser (drawn, so in the drawn part, shown as
    // its drawn vertical); no leg.
    assert!(near(f(san, "drawn_ft"), 19.0), "built {build}: {san}");
    assert!(near(f(san, "drawn_vertical_ft"), 9.0), "built {build}: {san}");
    assert!(near(f(san, "inferred_horizontal_ft"), 0.0), "built {build}: {san}");
    assert!(near(f(san, "vertical_ft"), 0.0), "built {build}: {san}");
    // Every takeoff pipe line: its horizontal and vertical feet sum to its quantity.
    for l in t["lines"].as_array().expect("lines").iter().filter(|l| l["category"] == "pipe") {
        assert!((f(l, "horizontal_ft") + f(l, "vertical_ft") - f(l, "qty")).abs() < 0.0015, "{l}");
    }

    // The BOM's pipe lines carry the same split as properties, no new items.
    let bom = s.execute("bim.bom", &json!({"group_by": "level"})).expect("bom");
    let pipes: Vec<&Value> = bom["lines"].as_array().expect("lines").iter().filter(|l| l["category"] == "pipe").collect();
    assert!(!pipes.is_empty(), "{}", bom["lines"]);
    for l in &pipes {
        assert!((f(l, "horizontal_ft") + f(l, "vertical_ft") - f(l, "net")).abs() < 0.015, "{l}");
    }
    let bom_vertical: f64 = pipes.iter().map(|l| f(l, "vertical_ft")).sum();
    assert!(near(bom_vertical, 16.25), "7.25 ft leg and 9 ft riser: {bom_vertical}");
    assert!(
        !bom["lines"].as_array().expect("lines").iter().any(|l| l["item"].as_str().is_some_and(|i| i.to_ascii_lowercase().contains("vertical"))),
        "no new items"
    );

    // mep.qty's totals and its log line give the same split.
    s.log.clear();
    let q = s.execute("mep.qty", &json!({"group_by": "level_system"})).expect("qty");
    let qcw = &q["totals"]["pipe_by_system"]["CW"];
    for k in ["drawn_ft", "drawn_vertical_ft", "inferred_horizontal_ft", "vertical_ft", "horizontal_ft", "total_ft"] {
        assert!((f(qcw, k) - f(cw, k)).abs() < 0.015, "{k}: mep.qty {qcw} vs takeoff {cw}");
    }
    let log = s.log.join("\n");
    let line = log.lines().find(|l| l.starts_with("Pipe by system")).unwrap_or_else(|| panic!("no split line in the log: {log}"));
    assert!(line.contains("CW ") && line.contains(" inferred horizontal + ") && line.contains("SAN "), "{line}");
    assert!(line.contains(&format!("{} vertical legs", f(qcw, "vertical_ft"))), "{line}");
}

#[test]
fn the_spec_takeoff_splits_pipe_into_drawn_inferred_horizontal_and_vertical() {
    check(false);
}

#[test]
fn the_built_takeoff_splits_pipe_into_drawn_inferred_horizontal_and_vertical() {
    check(true);
}
