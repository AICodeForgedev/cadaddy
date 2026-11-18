//! Q6749: a circuit to a load on the site (a vehicle charger) that the documents lay out as a
//! feeder (a one-line's line from its panel, sized for the load's rating) is still its panel's
//! branch circuit: its conductors are the panel schedule's wire, never under its breaker's least
//! (NEC 240.4), the design makeup kept beside the built one; every piece carries its circuit; it
//! leaves the building below grade. Made-up building, panel and tags only.

use cadaddy_engine::Session;
use cadaddy_engine::doc::Drawing;
use cadaddy_engine::doc::props;
use serde_json::{Value, json};

/// A one-storey 40' x 30' building (inch drawing), panel PQ inside; charger VC-3 standing on the
/// site 100' east, and sign SG-1 60' north. Panel PQ's schedule: circuit 31 the charger (60 A two
/// pole, #6 printed), circuit 35 the sign (40 A, #12 printed: under its breaker). The one-line
/// laid both as feeders sized by the loads' ratings: #8 and #12.
fn site_loads() -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Site Loads", None);
    let feeder = |tag: &str, to: &str, size: &str, ground: &str| {
        json!({"tag": tag, "from": "PQ", "to": to, "sets": 1, "phases": 2, "size": size, "material": "cu", "neutrals": 1, "grounds": 1,
               "ground_size": ground, "conduits": 1, "conduit_in": 0.75, "entry": "top",
               "source": "inferred (code): the feeder the one-line leaves unsized, built for the rating of the gear it feeds"})
    };
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]}],
        "shells": {"L1": [[0.0, 0.0, 480.0, 360.0]]},
        "mep": {
            "systems": [
                {"name": "E-FEEDER", "layer": "E-FEEDER", "kind": "conduit", "size_in": [1, 0], "bottom_ft": 10},
                {"name": "E-UG", "layer": "E-UG", "kind": "conduit", "size_in": [1, 0], "bottom_ft": -1.5}
            ],
            "equipment": [
                {"tag": "PQ", "kind": "panel", "level": "L1", "min": [24, 100], "max": [44, 106], "height_ft": 4, "bottom_ft": 2.5},
                {"tag": "VC-3", "kind": "ev_charger", "level": "L1", "min": [1590, 94], "max": [1602, 106], "height_ft": 5, "bottom_ft": 0,
                 "sources": {"site": "outside the building"}},
                {"tag": "SG-1", "kind": "sign", "level": "L1", "min": [200, 1080], "max": [260, 1086], "height_ft": 6, "bottom_ft": 0,
                 "properties": {"CIRCUIT": "PQ-35"}, "sources": {"site": "outside the building"}}
            ],
            "panel_schedules": [{"panel": "PQ", "header": {"volts/phase": "120/208V 3PH"}, "circuits": [
                {"number": "31", "description": "VEHICLE CHARGER VC-3", "breaker": "60/2", "poles": 2, "wire": "6"},
                {"number": "35", "description": "PYLON SIGN", "breaker": "40/1", "poles": 1, "wire": "12"}
            ]}],
            "feeders": [feeder("PQ-VC-3", "VC-3", "8", "10"), feeder("XX", "SG-1", "12", "12")]
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s
}

fn spec_of(s: &Session) -> Value {
    serde_json::from_str(s.doc().expect("doc").building_spec.as_deref().unwrap_or("{}")).expect("spec json")
}

/// The model's pieces (raceway and wire) of the feeder routed `PQ→<to>`: (atom, size, circuit,
/// lowest z feet).
fn pieces_to(s: &Session, to: &str) -> Vec<(String, String, String, f64)> {
    let d = s.doc().expect("doc");
    let mut out = Vec::new();
    for e in d.model.iter() {
        let ps = props::read(&e.common.xdata);
        let g = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
        let atom = g("atom");
        if atom.is_empty() {
            continue;
        }
        let of = ps.get("conductors_of_feeder").and_then(|p| p.source.doc.clone()).unwrap_or_default();
        let feeder = g("feeder");
        let ours = of.contains(&format!("→{to}")) || feeder.contains(&format!("→{to}")) || g("run").contains(&format!("PQ→{to}"));
        if !ours {
            continue;
        }
        let z = |k: &str| g(k).split(',').nth(2).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(f64::NAN) / 12.0;
        out.push((atom, g("size"), g("circuit"), z("start").min(z("end"))));
    }
    out
}

#[test]
fn a_site_load_laid_as_a_feeder_is_its_panels_branch_circuit_sized_by_the_schedule() {
    let mut s = site_loads();
    let r = s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("route all");
    eprintln!("conduit.reroute feeders: {:#}", r["feeders"]);
    // What was built, said before any assert (the before/after numbers of the fix).
    {
        let sp = spec_of(&s);
        let built = s.execute("model.build", &json!({"route": false})).expect("build");
        assert!(built["atoms"].as_u64().unwrap_or(0) > 0, "{built}");
        for f in sp["mep"]["feeders"].as_array().into_iter().flatten() {
            let to = f["to"].as_str().unwrap_or_default();
            let ps = pieces_to(&s, to);
            let circuits: std::collections::BTreeSet<&str> = ps.iter().map(|p| p.2.as_str()).collect();
            let wires: std::collections::BTreeSet<&str> = ps.iter().filter(|p| p.0 == "wire").map(|p| p.1.as_str()).collect();
            let low = ps.iter().filter(|p| p.0 != "wire" && p.3.is_finite()).map(|p| p.3).fold(f64::NAN, f64::max);
            eprintln!(
                "PROBE {to}: spec {} ground {} entries {}/{}; {} pieces, circuits {circuits:?}, wire sizes {wires:?}, highest raceway bottom {low:.1} ft",
                f["size"],
                f["ground_size"],
                f["from_entry"],
                f["entry"],
                ps.len()
            );
        }
    }
    assert_eq!((r["feeders"]["branch_circuits"].as_u64(), r["feeders"]["branch_corrected"].as_u64()), (Some(2), Some(2)), "{r}");
    let sp = spec_of(&s);
    let f = |to: &str| sp["mep"]["feeders"].as_array().into_iter().flatten().find(|f| f["to"] == to).cloned().unwrap_or(Value::Null);
    // The charger: the schedule's #6 (#8 carries 50 A, under its 60 A breaker), the design beside it.
    let vc = f("VC-3");
    assert_eq!((vc["size"].as_str(), vc["ground_size"].as_str()), (Some("6"), Some("10")), "{vc:#}");
    let src = vc["source"].as_str().unwrap_or_default();
    assert!(src.contains("design 2#8 + 1#8N + 1#10G") && src.contains("branch circuit PQ-31"), "{src}");
    // The sign: the printed #12 is under its 40 A breaker: #8 (NEC 240.4), ground #10.
    let sg = f("SG-1");
    assert_eq!((sg["size"].as_str(), sg["ground_size"].as_str()), (Some("8"), Some("10")), "{sg:#}");
    // Both leave the building below grade (never an aerial run across the site).
    for x in [&vc, &sg] {
        assert_eq!((x["from_entry"].as_str(), x["entry"].as_str()), (Some("bottom"), Some("bottom")), "{x:#}");
    }
    // Every piece carries its circuit; its wire is the corrected size; no piece in the air.
    // (The model was built by the measurement above.)
    for (to, circuit, size) in [("VC-3", "PQ-31", "6"), ("SG-1", "PQ-35", "8")] {
        let ps = pieces_to(&s, to);
        eprintln!("{to}: {} pieces: {:?}", ps.len(), ps.iter().take(12).collect::<Vec<_>>());
        assert!(!ps.is_empty(), "{to}: its pieces are built");
        assert!(ps.iter().all(|p| p.2 == circuit), "{to}: every piece carries circuit {circuit}: {ps:?}");
        // Its phases (and neutral) the corrected size, its ground #10 (NEC Table 250.122).
        let wires: std::collections::BTreeSet<&str> = ps.iter().filter(|p| p.0 == "wire").map(|p| p.1.as_str()).collect();
        let want: std::collections::BTreeSet<String> = [format!("#{size}"), "#10".to_string()].into_iter().collect();
        assert_eq!(wires, want.iter().map(String::as_str).collect(), "{to}");
        let runs: Vec<&(String, String, String, f64)> = ps.iter().filter(|p| p.0 != "wire" && p.3.is_finite()).collect();
        assert!(runs.iter().all(|p| p.3 < 5.0), "{to}: no raceway hung across the site: {runs:?}");
    }
    // A second routing corrects nothing more.
    let again = s.execute("conduit.reroute", &json!({"feeders": "all"})).expect("route again");
    assert_eq!(again["feeders"]["branch_corrected"], 0, "{again}");
}
