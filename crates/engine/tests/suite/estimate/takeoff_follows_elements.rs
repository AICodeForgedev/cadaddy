//! Q6804: once the model is built, the pipe, duct, conduit and cable lengths of `mep.qty`,
//! `bim.bom` and `bim.takeoff` (and the quantities summary `mep.qty` prints) are the sum of the
//! built elements' own lengths, from their bodies, per level, system and size; a copy, a scale
//! along the run, an erase and a copy up a storey change them by exactly that piece's length, and
//! a system only the model has (its runs gone from the spec) still has its line. Made-up model.

use cadaddy_engine::Session;
use cadaddy_engine::doc::{EntityKind, Handle};
use serde_json::{Value, json};

/// Feet in drawing units (inches).
const FT: f64 = 12.0;

fn spec() -> Value {
    json!({
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 14, "ceiling_ft": 9, "region": [-1000, -1000, 1000, 1000]},
            {"name": "L2", "elevation_ft": 14, "height_ft": 12, "ceiling_ft": 9, "region": [-1000, -1000, 1000, 1000]}
        ],
        "mep": {
            "systems": [
                {"name": "CW", "layer": "P-DOMW-CW", "kind": "pipe", "size_in": [2, 0], "bottom_ft": 10},
                {"name": "ST", "layer": "P-STRM", "kind": "pipe", "size_in": [4, 0], "bottom_ft": 11},
                {"name": "SA", "layer": "M-DUCT-SUPP", "kind": "duct", "size_in": [12, 8], "bottom_ft": 9}
            ],
            "runs": [
                // Three cold-water pipes, 10' each.
                {"system": "CW", "level": "L1", "points": [[0, 0], [120, 0]], "size_in": [2, 0], "bottoms_ft": [10]},
                {"system": "CW", "level": "L1", "points": [[0, 60], [120, 60]], "size_in": [2, 0], "bottoms_ft": [10]},
                {"system": "CW", "level": "L1", "points": [[0, 120], [120, 120]], "size_in": [2, 0], "bottoms_ft": [10]},
                // A storm pipe, 10'.
                {"system": "ST", "level": "L1", "points": [[0, 300], [120, 300]], "size_in": [4, 0], "bottoms_ft": [11]},
                // A supply duct, 20'.
                {"system": "SA", "level": "L1", "points": [[0, 500], [240, 500]], "size_in": [12, 8], "bottoms_ft": [9]}
            ]
        }
    })
}

fn built() -> Session {
    let mut s = Session::new();
    s.execute("bspec.set", &json!({"replace": true, "spec": spec()})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

/// The tags the build put on an element.
fn tags(s: &Session, h: Handle) -> Vec<String> {
    let d = s.doc().expect("doc");
    d.entity(h).map(|e| e.common.xdata.iter().map(|t| t.value.clone()).collect()).unwrap_or_default()
}

/// The built segments of `system` (handles, in the order built).
fn segments(s: &Session, system: &str) -> Vec<Handle> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| matches!(e.kind, EntityKind::Mesh(_)))
        .filter(|e| {
            let x: Vec<&str> = e.common.xdata.iter().map(|t| t.value.as_str()).collect();
            x.contains(&"part:segment") && x.contains(&format!("system:{system}").as_str())
        })
        .map(|e| e.handle)
        .collect()
}

/// `mep.qty`'s pipe or duct length of a level and system (0 when it has no row).
fn qty_ft(q: &Value, list: &str, level: &str, system: &str) -> f64 {
    q[list]
        .as_array()
        .expect("rows")
        .iter()
        .filter(|r| r["level"] == level && r["system"] == system)
        .map(|r| r["length_ft"].as_f64().expect("length"))
        .sum()
}

/// `bim.bom`'s pipe feet of a system on a level (0 when it has no line).
fn bom_pipe_ft(s: &mut Session, level: &str, system: &str) -> f64 {
    let b = s.execute("bim.bom", &json!({"group_by": "level"})).expect("bom");
    b["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .filter(|l| l["category"] == "pipe" && l["level"] == level && l["item"].as_str().is_some_and(|i| i.starts_with(&format!("{system} "))))
        .map(|l| l["net"].as_f64().expect("net"))
        .sum()
}

fn near(got: f64, want: f64) -> bool {
    (got - want).abs() <= 0.011 + want.abs() * 0.001
}

#[test]
fn pipe_and_duct_lengths_follow_the_built_elements() {
    let mut s = built();
    let cw = segments(&s, "CW");
    assert_eq!(cw.len(), 3, "three cold-water pipes built");
    let q = s.execute("mep.qty", &json!({})).expect("qty");
    assert!(near(qty_ft(&q, "pipes", "L1", "CW"), 30.0), "{}", q["pipes"]);
    assert!(near(qty_ft(&q, "ducts", "L1", "SA"), 20.0), "{}", q["ducts"]);
    assert!(near(bom_pipe_ft(&mut s, "L1", "CW"), 30.0));

    // A copy 2' aside: one more 10' pipe of its system, size and level.
    let first = cw[0].hex();
    s.execute("copy", &json!({"handles": [first], "delta": [0, 2.0 * FT]})).expect("copy");
    let q = s.execute("mep.qty", &json!({})).expect("qty");
    assert!(near(qty_ft(&q, "pipes", "L1", "CW"), 40.0), "a copied pipe counts: {}", q["pipes"]);
    assert!(near(bom_pipe_ft(&mut s, "L1", "CW"), 40.0), "the BOM line follows");
    assert!(near(q["totals"]["pipe_length_ft"].as_f64().expect("total"), 50.0), "the summary is of the same elements: {}", q["totals"]);
    // Its hangers follow too: 2" at 8': each 10' pipe 2.
    let h = q["hangers"].as_array().expect("hangers").iter().find(|r| r["system"] == "CW").cloned().expect("CW hangers");
    assert_eq!(h["count"], 8, "{h}");

    // The first pipe scaled ×2 along its own axis from its start: 10' longer.
    s.execute("3dscale", &json!({"handles": [first], "base": [0, 0, 10.0 * FT], "factor": 2.0, "axis": "x"})).expect("3dscale");
    let q = s.execute("mep.qty", &json!({})).expect("qty");
    assert!(near(qty_ft(&q, "pipes", "L1", "CW"), 50.0), "a scaled pipe counts its new length: {}", q["pipes"]);

    // Erase the copy: exactly its 10' come off.
    let copy = segments(&s, "CW").into_iter().find(|h| !cw.contains(h)).expect("the copy");
    s.execute("erase", &json!({"handles": [copy.hex()]})).expect("erase");
    let q = s.execute("mep.qty", &json!({})).expect("qty");
    assert!(near(qty_ft(&q, "pipes", "L1", "CW"), 40.0), "an erased pipe is gone: {}", q["pipes"]);

    // A duct copied: its length, area and weight follow.
    let sa = segments(&s, "SA");
    s.execute("copy", &json!({"handles": [sa[0].hex()], "delta": [0, 3.0 * FT]})).expect("copy duct");
    let q = s.execute("mep.qty", &json!({})).expect("qty");
    let duct = q["ducts"].as_array().expect("ducts").iter().find(|r| r["system"] == "SA").cloned().expect("SA");
    assert!(near(duct["length_ft"].as_f64().expect("ft"), 40.0), "{duct}");
    // 12x8: perimeter 40" over 40'.
    assert!(near(duct["area_sqft"].as_f64().expect("area"), 40.0 / 12.0 * 40.0), "{duct}");
    // The check: per system, the takeoff is the sum of its elements' own lengths.
    for (list, system) in [("pipes", "CW"), ("pipes", "ST"), ("ducts", "SA")] {
        let own: f64 = segments(&s, system)
            .iter()
            .map(|h| s.execute("bim.element", &json!({"handle": h.hex()})).expect("element")["quantity"]["length_ft"].as_f64().expect("ft"))
            .sum();
        assert!(near(qty_ft(&q, list, "L1", system), own), "{system}: takeoff {} vs elements {own}", qty_ft(&q, list, "L1", system));
    }
}

#[test]
fn a_pipe_copied_up_a_storey_is_a_line_of_that_storey() {
    let mut s = built();
    let cw = segments(&s, "CW");
    s.execute("copy", &json!({"handles": [cw[1].hex()], "delta": [0, 0, 14.0 * FT]})).expect("copy up");
    let up = segments(&s, "CW").into_iter().find(|h| !cw.contains(h)).expect("the copy");
    assert!(tags(&s, up).iter().any(|t| t == "L2"), "the copy is filed under L2: {:?}", tags(&s, up));
    let q = s.execute("mep.qty", &json!({})).expect("qty");
    assert!(near(qty_ft(&q, "pipes", "L2", "CW"), 10.0), "{}", q["pipes"]);
    assert!(near(qty_ft(&q, "pipes", "L1", "CW"), 30.0), "{}", q["pipes"]);
    assert!(near(bom_pipe_ft(&mut s, "L2", "CW"), 10.0));
}

#[test]
fn a_system_only_the_model_has_keeps_its_line() {
    let mut s = built();
    // The storm system and its run leave the spec; its built pipe stays in the model.
    let mut sp = spec();
    sp["mep"]["systems"].as_array_mut().expect("systems").retain(|x| x["name"] != "ST");
    sp["mep"]["runs"].as_array_mut().expect("runs").retain(|x| x["system"] != "ST");
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    assert_eq!(segments(&s, "ST").len(), 1, "the storm pipe is still built");
    let q = s.execute("mep.qty", &json!({})).expect("qty");
    let st = q["pipes"].as_array().expect("pipes").iter().find(|r| r["system"] == "ST").cloned().expect("an ST line");
    assert_eq!((st["size"].as_str(), st["kind"].as_str()), (Some("4\""), Some("pipe")), "{st}");
    assert!(near(st["length_ft"].as_f64().expect("ft"), 10.0), "{st}");
    assert!(near(bom_pipe_ft(&mut s, "L1", "ST"), 10.0));
}

#[test]
fn before_a_build_the_takeoff_is_of_the_spec() {
    let mut s = Session::new();
    s.execute("bspec.set", &json!({"replace": true, "spec": spec()})).expect("spec");
    let q = s.execute("mep.qty", &json!({})).expect("qty");
    assert!(near(qty_ft(&q, "pipes", "L1", "CW"), 30.0), "{}", q["pipes"]);
    assert!(near(qty_ft(&q, "pipes", "L1", "ST"), 10.0), "{}", q["pipes"]);
}
