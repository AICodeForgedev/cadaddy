//! The structural sections' typical details built along every wall of their condition (Q6789):
//! a made-up two-storey building whose second floor's joists run beside its long outside walls,
//! and a sections sheet whose outside-wall detail calls flat blocking to the first joist with a
//! tie at each block. Before: none of it was built (no blocking, no ties, no connector trade).

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

/// Wall thickness, inches; the plate: 40' long (east-west), 30' wide.
const T: f64 = 5.5;
const LEN: f64 = 480.0;
const WID: f64 = 360.0;

/// One storey at `ox`: the outside walls and two walls across the building (north-south) the
/// joists bear on.
fn storey(s: &mut Session, ox: f64) {
    layer(s, "A-WALL");
    rect(s, [ox, 0.0], [ox + LEN, WID]);
    rect(s, [ox + T, T], [ox + LEN - T, WID - T]);
    for x in [160.0, 320.0] {
        for dx in [-T / 2.0, T / 2.0] {
            line(s, [ox + x + dx, T], [ox + x + dx, WID - T]);
        }
    }
}

/// The sections sheet's details as the job reads them (`trades.sections`): an outside wall the
/// joists run beside, and a wall the joists hang from on a ledger.
fn sections() -> Value {
    json!({"details": [
        {"source": "S-9 SECTION 2", "exterior": true, "parts": [
            {"kind": "blocking", "text": "(2) 2X4 BLOCKING W/ (4) 10D NAILS @ 2'-0\" OC.", "lumber": "2x4", "plies": 2, "spacing_in": 24.0, "per_place": 1},
            {"kind": "tie", "text": "SIMPSON T7 @ EA. BLOCKING MEMBER TO DOUBLE TOP PL.", "product": "SIMPSON T7", "each": "blocking", "per_place": 1}
        ]},
        {"source": "S-9 SECTION 4", "parts": [
            {"kind": "hanger", "text": "SIMPSON HG8 HANGER @ EA. JOIST", "product": "SIMPSON HG8", "each": "joist", "per_place": 1},
            {"kind": "ledger", "text": "CONT. 2X8 LEDGER", "lumber": "2x8", "plies": 1, "per_place": 1}
        ]}
    ]})
}

fn building(with_sections: bool) -> Session {
    let mut s = Session::new();
    let mut levels = Vec::new();
    for (i, name) in ["1", "2"].iter().enumerate() {
        let ox = i as f64 * 2000.0;
        storey(&mut s, ox);
        levels.push(
            json!({"name": name, "elevation_ft": i as f64 * 10.0, "height_ft": 10, "ceiling_ft": 9, "region": [ox - 100.0, -100, ox + 700.0, 500]}),
        );
    }
    let mut spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "stack": true,
        "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": T, "from": "pairs"}],
        "floor_framing": [{"level": "2", "member": "joist", "spacing_in": 24.0, "depth_in": 11.875, "spacing_status": "read", "depth_status": "read", "source": "S-2: 11 7/8\" I-JOISTS @ 24\" OC"}],
    });
    if with_sections {
        spec["trades"] = json!({"sections": sections()});
    }
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s
}

fn count(s: &mut Session, q: Value) -> f64 {
    s.execute("bim.count", &q).map(|v| v["count"].as_f64().unwrap_or(0.0)).unwrap_or(0.0)
}

/// The detail's blocking pieces' plan boxes (lo, hi), drawing units.
fn blocks(s: &mut Session) -> Vec<([f64; 2], [f64; 2])> {
    let found =
        s.execute("bim.props.find", &json!({"where": {"atom": "blocking", "type": "flat blocking to the first joist"}, "limit": 5000})).unwrap();
    let hs: Vec<String> = found["handles"].as_array().unwrap().iter().filter_map(|h| h.as_str().map(str::to_string)).collect();
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| hs.contains(&e.handle.hex()))
        .filter_map(|e| {
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            lo[0].is_finite().then_some((lo, hi))
        })
        .collect()
}

/// The outside walls the joists run beside get the detail's blocking at its spacing from the wall
/// to the first joist, a tie at each block in the connectors trade (counted by product, linked to
/// the blocking and the joist), along both long walls: per wall about its length over the spacing
/// (+1). The walls the joists bear on, and the detail for hung joists (none hang here), lay
/// nothing.
#[test]
fn a_typical_section_is_built_along_every_wall_of_its_condition() {
    let mut before = building(false);
    assert_eq!(count(&mut before, json!({"trade": "connectors"})), 0.0);

    let mut s = building(true);
    let joists = count(&mut s, json!({"trade": "framing", "kind": "joist", "level": "2"}));
    assert!(joists > 0.0, "level 2 is framed");
    let ties = s.execute("bim.count", &json!({"trade": "connectors", "kind": "tie", "level": "2", "group_by": "item"})).unwrap();
    let rows = ties["rows"].as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 1, "one product: {ties}");
    assert_eq!(rows[0]["item"], json!("SIMPSON T7"), "{ties}");
    let n_ties = ties["count"].as_f64().unwrap_or(0.0);
    // Two long walls of about 40' at 24": 21 places each, less the few where the joist line is
    // cut over a bearing wall.
    let per_wall = (LEN / 24.0).floor() + 1.0;
    assert!(n_ties >= 2.0 * per_wall - 6.0 && n_ties <= 2.0 * per_wall, "ties {n_ties} (about {} expected): {ties}", 2.0 * per_wall);
    let detail_blocking = blocks(&mut s);
    assert_eq!(detail_blocking.len() as f64, n_ties, "one tie a block: {} blocks", detail_blocking.len());
    // Each block runs from the wall over its plate to the first joist: under 3', across the long
    // walls, by them. Level 2 is stacked at x 2000 on.
    for (lo, hi) in &detail_blocking {
        assert!(hi[0] - lo[0] < 4.0, "across the wall: {lo:?} {hi:?}");
        assert!(hi[1] - lo[1] <= 36.0 + 1.0, "{lo:?} {hi:?}");
        assert!(lo[1] < 45.0 || hi[1] > WID - 45.0, "by the long walls: {lo:?} {hi:?}");
    }
    // Nothing hangs: no ledger and no hanger.
    assert_eq!(count(&mut s, json!({"trade": "framing", "kind": "ledger"})), 0.0);
    assert_eq!(count(&mut s, json!({"trade": "connectors", "kind": "hanger"})), 0.0);
    // The tie says its detail and joins its block and joist.
    let h = s.execute("bim.props.find", &json!({"where": {"atom": "tie"}, "limit": 1})).unwrap()["handles"][0].clone();
    let props = s.execute("bim.props.get", &json!({"handles": [h]})).unwrap().to_string();
    assert!(props.contains("S-9 SECTION 2") && props.contains("SIMPSON T7"), "{props}");
    // Rebuilding the framing alone replaces the connectors too (built together).
    let b = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    assert_eq!(count(&mut s, json!({"trade": "connectors", "kind": "tie", "level": "2"})), n_ties, "{b}");
}
