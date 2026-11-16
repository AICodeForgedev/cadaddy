//! Q6677: a circuit whose loads stand on the site (outside the building, at grade) is carried by
//! its site/underground raceway. The branch router never lays building branch raceway out across
//! the site; a run already there for the circuit is not laid twice; with none, the router proposes
//! one below grade, never an aerial run.

use cadaddy_engine::Session;
use cadaddy_engine::doc::Drawing;
use serde_json::{Value, json};

/// A device tag at (x, y) feet on `circuit`.
fn device(n: usize, kind: &str, x: f64, y: f64, circuit: &str, mount_in: &str) -> Value {
    json!({"id": format!("device:L1:{n}"), "kind": kind, "level": "L1", "at_ft": [x, y], "fields": {
        "type": {"value": "A", "source": "plan"},
        "symbol": {"value": format!("{:X}", 0x2F0 + n), "source": "plan"},
        "sheet": {"value": "E-1", "source": "plan"},
        "circuit": {"value": circuit, "source": "plan"},
        "mount_height_in": {"value": mount_in, "source": "note"}
    }})
}

fn circuit(label: &str) -> Value {
    json!({"id": format!("circuit:L1:E-1:{label}"), "kind": "circuit", "level": "L1", "at_ft": [0.0, 0.0], "fields": {
        "circuit": {"value": label, "source": "plan"},
        "panel": {"value": "P", "source": "plan"},
        "sheet": {"value": "E-1", "source": "plan"},
        "conductors": {"value": "2#12 + 1#12G", "source": "default"},
        "conduit": {"value": "3/4\" EMT", "source": "default"},
        "route": {"value": "estimated route", "source": "rule"}
    }})
}

/// The building's outline: a made-up 40' x 30' storey at the origin (inch drawing), its shell box.
const SHELL: [[f64; 4]; 1] = [[0.0, 0.0, 480.0, 360.0]];

/// How far `p` (inches) lies outside the building's outline, feet (0 inside).
fn outside_ft(p: [f64; 2]) -> f64 {
    let dx = (0.0 - p[0]).max(p[0] - 480.0).max(0.0);
    let dy = (0.0 - p[1]).max(p[1] - 360.0).max(0.0);
    dx.max(dy) / 12.0
}

/// A one-storey box building, panel P inside. Circuit P-3: receptacles in the building. Circuit
/// P-1: two pole lights 60' east of the building, fed by the site plan's buried run from P to pole
/// 1 and on to pole 2. Circuit P-7: a pole light 60' south, fed by a buried conduit the underground
/// plan draws (no circuit in its id). Circuit P-5: a sign 50' west, standing at grade with no
/// buried run drawn to it. Each site load is equipment carrying its circuit (its connection is
/// built beside it); none carries the site work's own mark: only where it stands says it is the
/// site's.
fn site_building() -> (Session, Value) {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Site Plan", None);
    let tags = vec![
        device(1, "receptacle", 20.0, 15.0, "P-3", "18"),
        device(2, "receptacle", 30.0, 15.0, "P-3", "18"),
        device(3, "receptacle", 20.0, 25.0, "P-3", "18"),
        device(4, "receptacle", 30.0, 25.0, "P-3", "18"),
        circuit("P-3"),
        circuit("P-1"),
        circuit("P-7"),
        circuit("P-5"),
    ];
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]}],
        "shells": {"L1": SHELL},
        "tags": tags,
        "mep": {
            "systems": [{"name": "E-UG", "layer": "E-UG", "kind": "conduit", "size_in": [1, 0], "bottom_ft": -1.5}],
            "runs": [
                // The site plan's buried run of P-1: out of the panel to pole 1, then on to pole 2.
                {"id": "circuit:L1:buried:P-1#S-1.0", "system": "E-UG", "level": "L1", "points": [[34, 106], [34, 120], [1200, 120]],
                 "size_in": [1, 0], "bottoms_ft": [-1.5, -1.5], "size_source": "plan", "height_source": "plan", "source_sheet": "S-1"},
                {"id": "circuit:L1:buried:P-1#S-1.1", "system": "E-UG", "level": "L1", "points": [[1200, 120], [1200, 300]],
                 "size_in": [1, 0], "bottoms_ft": [-1.5], "size_source": "plan", "height_source": "plan", "source_sheet": "S-1"},
                // The underground plan's buried conduit to the south pole (no circuit in its id).
                {"id": "UG-7", "system": "E-UG", "level": "L1", "points": [[34, 106], [240, 106], [240, -720]],
                 "size_in": [1, 0], "bottoms_ft": [-2.0, -2.0], "size_source": "plan", "height_source": "plan", "source_sheet": "E-0"}
            ],
            "equipment": [
                {"tag": "P", "kind": "panel", "level": "L1", "min": [24, 100], "max": [44, 112], "height_ft": 4, "bottom_ft": 2.5,
                 "enclosure": {"top_entry_in": [10.0, 4.0], "bottom_entry_in": [10.0, 4.0], "gutter_in": [0.0, 0.0]}},
                // Two pole lights 60' east (P-1) and one 60' south (P-7), and a sign 50' west (P-5),
                // each standing at grade on the site, its circuit on its record.
                {"tag": "POLE-1", "kind": "pole", "level": "L1", "min": [1194, 114], "max": [1206, 126], "height_ft": 20, "bottom_ft": 0,
                 "properties": {"CIRCUIT": "P-1"}},
                {"tag": "POLE-2", "kind": "pole", "level": "L1", "min": [1194, 294], "max": [1206, 306], "height_ft": 20, "bottom_ft": 0,
                 "properties": {"CIRCUIT": "P-1"}},
                {"tag": "POLE-3", "kind": "pole", "level": "L1", "min": [234, -726], "max": [246, -714], "height_ft": 20, "bottom_ft": 0,
                 "properties": {"CIRCUIT": "P-7"}},
                {"tag": "SIGN-1", "kind": "sign", "level": "L1", "min": [-600, 120], "max": [-576, 132], "height_ft": 6, "bottom_ft": 0,
                 "properties": {"CIRCUIT": "P-5"}}
            ]
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    let built = s.execute("model.build", &json!({})).expect("build");
    (s, built)
}

fn runs(s: &mut Session) -> Vec<Value> {
    let g = s.execute("bspec.get", &json!({})).expect("spec");
    g["spec"]["mep"]["runs"].as_array().cloned().unwrap_or_default()
}

fn pts(r: &Value) -> Vec<[f64; 2]> {
    r["points"].as_array().into_iter().flatten().filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?])).collect()
}

/// The building branch runs (`E-BRANCH`) that reach more than a wall thickness out of the
/// building's outline: (id, feet out).
fn branch_outside(rs: &[Value]) -> Vec<(String, f64)> {
    rs.iter()
        .filter(|r| r["system"] == "E-BRANCH")
        .filter_map(|r| {
            let far = pts(r).into_iter().map(outside_ft).fold(0.0, f64::max);
            (far > 1.0).then(|| (r["id"].as_str().unwrap_or_default().to_string(), far))
        })
        .collect()
}

/// The router's proposed buried runs of a circuit.
fn proposals<'a>(rs: &'a [Value], label: &str) -> Vec<&'a Value> {
    rs.iter()
        .filter(|r| r["system"] == "E-UG" && r["source_sheet"].as_str().is_some_and(|s| s.starts_with("route site circuit")))
        .filter(|r| r["id"].as_str().is_some_and(|id| id.contains(&format!(":buried:{label}#"))))
        .collect()
}

fn check(s: &mut Session, when: &str) {
    let rs = runs(s);
    let out = branch_outside(&rs);
    assert!(out.is_empty(), "{when}: building branch raceway out across the site: {out:?}");
    // The building's own circuit is still routed.
    assert!(rs.iter().any(|r| r["system"] == "E-BRANCH" && r["id"].as_str().is_some_and(|i| i.contains("P-3"))), "{when}: P-3 routed");
    // A circuit its site run (or the underground plan's conduit) reaches is not laid twice.
    assert!(proposals(&rs, "P-1").is_empty() && proposals(&rs, "P-7").is_empty(), "{when}");
    // The sign with no buried run: one proposed path below grade out of the panel to it.
    let p5 = proposals(&rs, "P-5");
    assert!(!p5.is_empty(), "{when}: a buried run proposed to the sign");
    for r in &p5 {
        let bottoms: Vec<f64> = r["bottoms_ft"].as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
        let flat = r["top_ft"].is_null();
        assert!(!flat || bottoms.iter().all(|b| *b < 0.0), "{when}: every flat piece below grade: {r}");
        assert_eq!(r["made"], json!("inferred"), "{when}: a proposal, not drawn: {r}");
    }
    let flat: Vec<&&Value> = p5.iter().filter(|r| r["top_ft"].is_null()).collect();
    assert_eq!(flat.len(), 1, "{when}: one path, not doubled: {flat:?}");
    let path = pts(flat[0]);
    let (first, last) = (path.first().copied().unwrap_or([0.0, 0.0]), path.last().copied().unwrap_or([0.0, 0.0]));
    assert!((first[0] - 34.0).abs() < 1.0 && (first[1] - 106.0).abs() < 1.0, "{when}: out of the panel: {path:?}");
    assert!(last[0] <= -560.0 && last[0] >= -620.0, "{when}: to the sign: {path:?}");
}

#[test]
fn site_loads_are_fed_underground_never_by_building_raceway_out_across_the_site() {
    let (mut s, _) = site_building();
    // Routed again (all feeders): no branch raceway out across the site; each site circuit
    // carried by its buried run, or one proposed below grade.
    s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("reroute");
    check(&mut s, "reroute");
    // The routing's report says so: the building's circuit routed, the site's carried or
    // proposed, no branch run out across the site, no site circuit a question.
    let r = s.execute("conduit.route", &json!({})).expect("report");
    let site = &r["site_loads"];
    assert_eq!(site["circuits"], json!(3), "{site}");
    assert_eq!(site["carried"], json!(2), "P-1 by its site run, P-7 by the underground plan's conduit: {site}");
    assert_eq!(site["proposed"], json!(1), "P-5's sign: {site}");
    assert_eq!(r["branch_outside_building"]["runs"], json!(0), "{}", r["branch_outside_building"]);
    assert!(r["circuit_lengths"].as_array().is_some_and(|a| a.iter().any(|c| c["circuit"] == "P-3")), "P-3 routed");
    assert!(
        !r["unrouted"].as_array().into_iter().flatten().any(|u| ["P-1", "P-5", "P-7"].contains(&u["circuit"].as_str().unwrap_or_default())),
        "a site circuit is no question for want of a device: {}",
        r["unrouted"]
    );
    // Routed again: the same, the proposal replaced, not doubled.
    s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("reroute again");
    check(&mut s, "second reroute");
    // A model build routes the same way.
    s.execute("model.build", &json!({})).expect("build");
    let r = s.execute("conduit.route", &json!({})).expect("report");
    assert_eq!((r["site_loads"]["carried"].clone(), r["site_loads"]["proposed"].clone()), (json!(2), json!(1)), "{}", r["site_loads"]);
    assert_eq!(r["branch_outside_building"]["runs"], json!(0), "{}", r["branch_outside_building"]);
}
