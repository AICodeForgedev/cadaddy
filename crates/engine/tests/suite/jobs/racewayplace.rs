//! Q6748 (test finding fix-raceway-type-by-location): the raceway was one material end to end,
//! EMT from the panel up through the roof to a rooftop unit's terminal box, and no piece of
//! equipment got a flexible whip. The raceway is chosen by where it runs: indoors the building's
//! (EMT), outdoors above grade the outdoor raceway (the spec's table, else rigid steel), and each
//! piece of equipment's final connection is a short flexible whip (liquidtight outdoors, flexible
//! metal conduit indoors), each piece saying why.

use cadaddy_engine::Session;
use cadaddy_engine::doc::Drawing;
use cadaddy_engine::doc::props;
use serde_json::{Value, json};

/// The made-up rooftop unit's and the indoor fan coil's circuits on panel QP.
const ROOF_CIRCUIT: &str = "QP-12,14";
const INDOOR_CIRCUIT: &str = "QP-3";

/// A two-level made-up building: panel QP on L1, a condensing unit on the roof (circuit
/// QP-12,14) and a fan coil hung in L1's ceiling (circuit QP-3), both carrying their circuits;
/// built and routed (each gets its disconnect beside it, and the circuit goes on to its terminal
/// box).
fn building() -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    let row = |n: &str, d: &str, a: &str, p: u32| json!({"number": n, "description": d, "breaker": a, "poles": p, "protection": [], "source": "X-2"});
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]},
            {"name": "Roof", "elevation_ft": 12, "height_ft": 10, "ceiling_ft": 8, "base": [0, 0]}
        ],
        "tags": [
            {"id": format!("circuit:Roof:X-301:{ROOF_CIRCUIT}"), "kind": "circuit", "level": "Roof", "at_ft": [44.0, 21.0], "fields": {
                "circuit": {"value": ROOF_CIRCUIT, "source": "plan"}, "panel": {"value": "QP", "source": "plan"}}},
            {"id": format!("circuit:L1:X-101:{INDOOR_CIRCUIT}"), "kind": "circuit", "level": "L1", "at_ft": [19.0, 21.0], "fields": {
                "circuit": {"value": INDOOR_CIRCUIT, "source": "plan"}, "panel": {"value": "QP", "source": "plan"}}}
        ],
        "mep": {
            "equipment": [
                {"tag": "QP", "kind": "panel", "level": "L1", "min": [-24, 110], "max": [-4, 130], "height_ft": 4, "bottom_ft": 2},
                {"tag": "CU-7", "kind": "condensing_unit", "level": "Roof", "min": [480.0, 240.0], "max": [516.0, 276.0], "height_ft": 3, "bottom_ft": 1,
                 "title": "CONDENSING UNIT SCHEDULE", "properties": {"CIRCUIT": ROOF_CIRCUIT, "PANEL": "QP"}},
                {"tag": "FCU-2", "kind": "fan_coil", "level": "L1", "min": [200.0, 240.0], "max": [236.0, 264.0], "height_ft": 1.5, "bottom_ft": 8,
                 "title": "FAN COIL SCHEDULE", "properties": {"CIRCUIT": INDOOR_CIRCUIT, "PANEL": "QP"}}
            ],
            "panel_schedules": [{"panel": "QP", "source": "X-2", "circuits": [row("3", "FCU-2", "20", 1), row("12", "CU-7", "30", 2)]}]
        }
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({"route": true})).expect("build");
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    s
}

/// A raceway piece of the model: its kind, type, length, and its `location` / `whip` / basis.
#[derive(Debug, Clone)]
struct Piece {
    kind: String,
    ty: String,
    item: String,
    length_ft: f64,
    location: String,
    whip: String,
    basis: String,
}

fn pieces(s: &Session, circuit: &str) -> Vec<Piece> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter_map(|e| {
            let ps = props::read(&e.common.xdata);
            let text = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
            (!text("atom").is_empty() && text("circuit") == circuit).then(|| Piece {
                kind: text("atom"),
                ty: text("type"),
                item: text("item"),
                length_ft: text("length_ft").parse().unwrap_or(0.0),
                location: text("location"),
                whip: text("whip"),
                basis: text("raceway_basis"),
            })
        })
        .collect()
}

fn sticks(ps: &[Piece]) -> Vec<&Piece> {
    ps.iter().filter(|p| p.kind == "conduit").collect()
}

#[test]
fn rooftop_raceway_is_rigid_and_the_unit_ends_in_a_liquidtight_whip() {
    let mut s = building();
    let ps = pieces(&s, ROOF_CIRCUIT);
    let st = sticks(&ps);
    assert!(!st.is_empty(), "the rooftop unit's circuit is laid: {ps:#?}");
    // Inside the building the building's raceway; never EMT out on the roof.
    assert!(st.iter().any(|p| p.ty == "EMT" && p.location.is_empty()), "EMT indoors: {st:#?}");
    let outdoors: Vec<&&Piece> = st.iter().filter(|p| p.location == "outdoors").collect();
    assert!(!outdoors.is_empty(), "the roof's raceway is outdoors: {st:#?}");
    assert!(outdoors.iter().all(|p| p.ty != "EMT"), "no EMT outdoors above grade: {outdoors:#?}");
    assert!(outdoors.iter().any(|p| p.ty == "RMC"), "rigid steel on the roof (the rules' outdoor raceway): {outdoors:#?}");
    assert!(outdoors.iter().filter(|p| p.whip.is_empty()).all(|p| p.basis.contains("RMC") || p.basis.contains("rigid")), "{outdoors:#?}");
    // One flexible whip at the unit: liquidtight outdoors, no longer than 6 ft.
    let whip: Vec<&&Piece> = st.iter().filter(|p| !p.whip.is_empty()).collect();
    assert!(!whip.is_empty(), "the unit's whip: {st:#?}");
    assert!(whip.iter().all(|p| p.ty == "LFMC" && p.whip == "CU-7"), "{whip:#?}");
    let whip_ft: f64 = whip.iter().map(|p| p.length_ft).sum();
    assert!(whip_ft > 0.0 && whip_ft <= 6.0 + 1e-6, "a short whip: {whip_ft} ft");
    // Where the material changes a combination coupling joins the two.
    assert!(ps.iter().any(|p| p.kind == "coupling" && p.item.contains("combination coupling")), "{ps:#?}");
    // The routing's report counts them.
    let r: Value = s.execute("conduit.reroute", &json!({})).expect("reroute");
    let bp = &r["raceway_by_place"];
    assert!(bp["whips"].as_u64().unwrap_or(0) >= 2 && bp["outdoorFtByRaceway"]["RMC"].as_f64().unwrap_or(0.0) > 0.0, "{bp:#}");
    assert!(bp["outdoorFtByRaceway"].get("EMT").is_none(), "{bp:#}");
}

#[test]
fn indoor_equipment_ends_in_a_flexible_metal_whip() {
    let s = building();
    let ps = pieces(&s, INDOOR_CIRCUIT);
    let st = sticks(&ps);
    assert!(!st.is_empty(), "the fan coil's circuit is laid: {ps:#?}");
    assert!(st.iter().all(|p| p.location.is_empty()), "all indoors: {st:#?}");
    assert!(st.iter().all(|p| p.ty != "RMC"), "{st:#?}");
    let whip: Vec<&&Piece> = st.iter().filter(|p| !p.whip.is_empty()).collect();
    assert!(!whip.is_empty() && whip.iter().all(|p| p.ty == "FMC" && p.whip == "FCU-2"), "one FMC whip at the fan coil: {st:#?}");
    let whip_ft: f64 = whip.iter().map(|p| p.length_ft).sum();
    assert!(whip_ft > 0.0 && whip_ft <= 6.0 + 1e-6, "{whip_ft}");
    // The rest is the building's raceway.
    assert!(st.iter().any(|p| p.ty == "EMT"), "{st:#?}");
}
