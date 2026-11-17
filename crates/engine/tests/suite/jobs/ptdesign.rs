//! The delegated slab and foundation design (Q6791): a made-up one-storey slab-on-grade building
//! whose PT tendon layout (pour 1) and forming plan (ribs, footings, two pours and the joint)
//! are pages of their own, read with `foundation.read` and built by `model.build` instead of
//! the default slab: the pours split at the joint, each drawn tendon on its line, the ribs and
//! the footings at their schedule size. Without the pages the default slab stands, and says so.

use cadaddy_doc::{Common, Drawing, EntityKind, LwPolyline, Space, Text};
use cadaddy_engine::Session;
use cadaddy_geom::{PolyVertex, Vec2, Vec3};
use serde_json::{Value, json};

use crate::helper::{run, scratch};

type P = [f64; 2];
const H: f64 = 0.1;

fn put(d: &mut Drawing, kind: EntityKind) {
    let _ = d.add(&Space::Model, Common::default(), kind);
}

fn line(d: &mut Drawing, a: P, b: P) {
    put(d, EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }));
}

fn text(d: &mut Drawing, at: P, t: &str, deg: f64) {
    put(
        d,
        EntityKind::Text(Text {
            insert: Vec3::new(at[0], at[1], 0.0),
            align_pt: None,
            height: H,
            value: t.into(),
            rotation: deg.to_radians(),
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        }),
    );
}

fn closed(d: &mut Drawing, pts: &[P]) {
    let vertices = pts.iter().map(|p| PolyVertex { p: Vec2::new(p[0], p[1]), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
    put(d, EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }));
}

/// A rib: two dashed lines `w` apart along the axis-aligned centreline `a`-`b`.
fn rib(d: &mut Drawing, a: P, b: P, w: f64) {
    let l = (b[0] - a[0]).hypot(b[1] - a[1]);
    let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
    for side in [-0.5, 0.5] {
        let o = [-u[1] * w * side, u[0] * w * side];
        let mut t = 0.0;
        while t < l {
            let e = (t + 0.1).min(l);
            line(d, [a[0] + o[0] + u[0] * t, a[1] + o[1] + u[1] * t], [a[0] + o[0] + u[0] * e, a[1] + o[1] + u[1] * e]);
            t += 0.2;
        }
    }
}

/// Pour 1's tendon layout (0.25 page units per foot: 40 ft x 48 ft): five slab tendons up the
/// page, three beam tendons across, identifiers past their ends, a strand list and a legend.
fn tendon_page() -> Drawing {
    let mut d = Drawing::default();
    closed(&mut d, &[[0.0, 0.0], [10.0, 0.0], [10.0, 12.0], [0.0, 12.0]]);
    for (i, x) in [1.0, 3.0, 5.0, 7.0, 9.0].into_iter().enumerate() {
        line(&mut d, [x, 0.0], [x, 12.0]);
        text(&mut d, [x - 0.15, -0.35], &format!("({})", i + 1), 0.0);
        text(&mut d, [x + 0.05, 5.8], "S-48", 90.0);
    }
    for (i, y) in [2.0, 6.0, 10.0].into_iter().enumerate() {
        line(&mut d, [0.0, y], [10.0, y]);
        text(&mut d, [10.15, y - 0.05], &format!("({})", i + 6), 0.0);
        text(&mut d, [4.2, y + 0.02], "B-40", 0.0);
    }
    text(&mut d, [13.0, 10.0], "*S-XX = SLAB TENDON", 0.0);
    text(&mut d, [13.0, 9.7], "*B-XX = BEAM TENDON", 0.0);
    for (x, t) in [(13.0, "MARK"), (13.8, "QTY.")] {
        text(&mut d, [x, 4.0], t, 0.0);
    }
    for (y, m, q) in [(3.7, "S-48", "5"), (3.4, "B-40", "3")] {
        text(&mut d, [13.0, y], m, 0.0);
        text(&mut d, [13.8, y], q, 0.0);
    }
    text(&mut d, [1.0, -1.5], "POST-TENSION TENDON LAYOUT - POUR 1", 0.0);
    text(&mut d, [1.0, -1.8], "SCALE: 1/8\" = 1'-0\"", 0.0);
    d
}

/// The forming plan, a quarter turn from the model (12 x 20 page units: 48 ft x 80 ft): four
/// perimeter ribs and one across the middle, three footings, the hold-down schedule, two pour
/// labels and the joint between them at 40 ft, the slab and rib notes.
fn forming_page() -> Drawing {
    let mut d = Drawing::default();
    let (w, e) = (0.21, 0.105);
    rib(&mut d, [e, 0.0], [e, 20.0], w);
    rib(&mut d, [12.0 - e, 0.0], [12.0 - e, 20.0], w);
    rib(&mut d, [0.0, e], [12.0, e], w);
    rib(&mut d, [0.0, 20.0 - e], [12.0, 20.0 - e], w);
    rib(&mut d, [0.3, 10.0], [11.7, 10.0], w);
    for c in [[1.0, 1.0], [8.0, 15.0], [4.0, 7.0]] {
        let h = 0.375;
        closed(&mut d, &[[c[0] - h, c[1] - h], [c[0] + h, c[1] - h], [c[0] + h, c[1] + h], [c[0] - h, c[1] + h]]);
        text(&mut d, [c[0] - 0.2, c[1] - 0.05], "F3.0A", 0.0);
    }
    text(&mut d, [14.0, 18.0], "HOLD-DOWN FOOTING SCHEDULE", 0.0);
    for (x, t) in [(14.0, "MARK"), (14.8, "QTY"), (15.4, "SIZE"), (17.6, "REINFORCEMENT")] {
        text(&mut d, [x, 17.7], t, 0.0);
    }
    for (x, t) in [(14.0, "F3.0A"), (14.8, "3"), (15.4, "3'-0\" X 3'-0\" X 1'-6\""), (17.6, "2x3 #5 X 2'-6\" EW BOT.")] {
        text(&mut d, [x, 17.4], t, 0.0);
    }
    text(&mut d, [5.7, 5.0], "POUR 1", 0.0);
    text(&mut d, [5.7, 15.0], "POUR 2", 0.0);
    line(&mut d, [0.0, 10.0], [12.0, 10.0]);
    text(&mut d, [2.0, 3.0], "4\" THICK PT SLAB ON GRADE", 0.0);
    text(&mut d, [2.0, 12.0], "0'-10\" WIDEx2'-2\" DEEP (TYP.)", 0.0);
    d
}

/// An 80 ft x 48 ft storey: its outside walls, built as level 1.
fn building() -> Session {
    let mut s = Session::new();
    if s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).is_err() {
        run(&mut s, "layer.current", json!({"name": "A-WALL"}));
    }
    let t = 7.25;
    for (a, b) in [([0.0, 0.0], [960.0, 576.0]), ([t, t], [960.0 - t, 576.0 - t])] {
        run(&mut s, "pline", json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true}));
    }
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1100, 700]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": 7.25, "from": "pairs"}]
    });
    run(&mut s, "bspec.set", json!({"replace": true, "spec": spec}));
    s
}

fn count(s: &mut Session, q: Value) -> Value {
    run(s, "bim.count", q)
}

fn rows(v: &Value) -> Vec<Value> {
    v["rows"].as_array().cloned().unwrap_or_default()
}

fn n(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}

#[test]
fn the_slab_is_built_from_its_delegated_design_not_the_default() {
    // No design read: one slab by the rule, and the build says so.
    let mut s = building();
    let r = run(&mut s, "model.build", json!({}));
    let notes = r["tradeNotes"].to_string();
    assert!(notes.contains("no slab or foundation design page was read"), "{notes}");
    let pours = count(&mut s, json!({"trade": "concrete", "kind": "pour", "group_by": "item"}));
    assert_eq!(rows(&pours).len(), 1, "{pours}");

    // The pages read: pour 1's layout and the forming plan.
    let dir = scratch("q6791");
    let mut files = Vec::new();
    for (name, page) in [("PT-1 tendon layout.dxf", tendon_page()), ("F1 forming plan.dxf", forming_page())] {
        let path = dir.join(name);
        std::fs::write(&path, cadaddy_io::write_dxf(&page)).unwrap();
        files.push(path.to_string_lossy().to_string());
    }
    let read = run(&mut s, "foundation.read", json!({"files": files}));
    assert_eq!(read["applied"], json!(true), "{read}");
    assert_eq!(read["design_pages"].as_array().map(Vec::len), Some(2), "{read}");
    assert_eq!(read["slab_in"], json!(4.0), "{read}");
    assert_eq!(read["rib_in"], json!([10.0, 26.0]), "{read}");

    let r = run(&mut s, "model.build", json!({"force": true}));
    assert!(!r["foundationDesign"].is_null(), "{r}");
    // Two pours split at the joint (40 ft of 80), each its share of the floor, 4" thick.
    let pours = count(&mut s, json!({"trade": "concrete", "kind": "pour", "group_by": "item"}));
    let slab: Vec<Value> = rows(&pours).into_iter().filter(|x| x["item"].as_str().is_some_and(|i| i.contains(", pour "))).collect();
    assert_eq!(slab.len(), 2, "{pours}");
    let total: f64 = slab.iter().map(|x| n(x, "area_sf")).sum();
    assert!((total - 80.0 * 48.0).abs() < 40.0, "{pours}");
    for x in &slab {
        assert!((n(x, "area_sf") - 40.0 * 48.0).abs() < 40.0, "{x}");
        assert!((n(x, "volume_cf") - n(x, "area_sf") * 4.0 / 12.0).abs() < 1.0, "{x}");
    }
    // Pour 1's eight drawn tendons: five 48 ft slab tendons, three 40 ft beam tendons, an anchor
    // at each end; pour 2 has no layout of its own, so its tendons are the rule's and said.
    let all = count(&mut s, json!({"trade": "concrete", "kind": "tendon"}));
    let rule = count(&mut s, json!({"trade": "concrete", "kind": "tendon", "made": "inferred"}));
    assert!(n(&rule, "count") > 0.0, "pour 2's tendons by the rule: {rule}");
    assert_eq!(n(&all, "count") - n(&rule, "count"), 8.0, "{all} {rule}");
    let len = n(&all, "length_ft") - n(&rule, "length_ft");
    assert!((len - (5.0 * 48.0 + 3.0 * 40.0)).abs() < 1.0, "{all} {rule}");
    let anchors = count(&mut s, json!({"trade": "concrete", "kind": "anchor"}));
    assert_eq!(n(&anchors, "count"), 2.0 * n(&all, "count"), "{anchors}");
    // Ribs and footings as model elements and pieces.
    let parts = count(&mut s, json!({"trade": "concrete", "kind": "pour", "group_by": "item"}));
    let item = |name: &str| rows(&parts).iter().filter(|x| x["item"] == json!(name)).map(|x| n(x, "count")).sum::<f64>();
    assert_eq!(item("concrete grade beam"), 5.0, "{parts}");
    assert_eq!(item("concrete footing"), 3.0, "{parts}");
    let d = s.doc().unwrap();
    let footings = d
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("concrete"))
        .filter(|e| e.common.xdata.iter().any(|t| t.value.as_str() == "kind:footing"))
        .count();
    assert_eq!(footings, 3);
    let notes = r["tradeNotes"].to_string();
    assert!(!notes.contains("no slab or foundation design page was read"), "{notes}");
}

#[test]
fn hostile_params_are_refused_never_a_panic() {
    let mut s = building();
    for p in [json!({}), json!({"files": 3}), json!({"files": [1, 2]}), json!({"files": "Z:/nowhere/at/all.pdf"}), json!({"files": ["x"], "apply": "yes"})] {
        let _ = s.execute("foundation.read", &p);
    }
    assert!(s.execute("foundation.read", &json!({"files": 3})).is_err());
}
