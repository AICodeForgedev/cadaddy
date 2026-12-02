//! A roof framed by its truss layout drawing (Q6690): each truss the layout draws is one member,
//! from bearing to bearing as drawn, laid onto the roof by the layout's grid bubbles; without a
//! layout the spacing rule's trusses span between the bearing walls, never across the roof's box.
//!
//! The made-up building of the finding: a 100' x 60' box with a double-loaded corridor (walls at
//! 26' and 34'), one storey under a framed roof. The layout (page inches at 1/8" = 1'): common
//! trusses CT1 (south side) and CT2 (north side) every 2' from the outside wall to the corridor's,
//! every fourth a gable GB1, five flat trusses FL01-FL05 across each end; grid bubbles 1-6 every
//! 20' and A, B, C at 0, 26' and 60'.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

/// The roof plan's region and the roof's corner on it (12 units a foot).
pub(crate) const ROOF_PLAN: [f64; 4] = [1700.0, -300.0, 3500.0, 1100.0];
const ROOF_AT: [f64; 2] = [2000.0, 0.0];

/// The layout as read (page inches): its plan page's trusses and grid bubbles, and the designs.
pub(crate) fn layout() -> Value {
    let s = 1.0 / 8.0;
    let p = |x: f64, y: f64| [2.0 + x * s, 2.0 + y * s];
    let mut trusses = Vec::new();
    let mut k = 0;
    let mut x = 4.0;
    while x <= 96.0 + 1e-9 {
        let (south, north) = if k % 4 == 0 { ("GB1", "GB1") } else { ("CT1", "CT2") };
        trusses.push(json!({"label": south, "a": p(x, 0.0), "b": p(x, 26.0), "labelled": k % 4 == 1}));
        trusses.push(json!({"label": north, "a": p(x, 34.0), "b": p(x, 60.0), "labelled": k % 4 == 1}));
        k += 1;
        x += 2.0;
    }
    for i in 0..5 {
        let label = format!("FL0{}", i + 1);
        for x in [0.5 + 0.5 * f64::from(i), 99.5 - 0.5 * f64::from(i)] {
            trusses.push(json!({"label": label, "a": p(x, 0.0), "b": p(x, 60.0), "labelled": true}));
        }
    }
    let mut bubbles = Vec::new();
    for i in 0..6 {
        bubbles.push(json!({"label": (i + 1).to_string(), "at": [p(20.0 * f64::from(i), 0.0)[0], 1.0], "vertical": true}));
    }
    for (l, y) in [("A", 0.0), ("B", 26.0), ("C", 60.0)] {
        bubbles.push(json!({"label": l, "at": [1.0, p(0.0, y)[1]], "vertical": false}));
    }
    let mut designs = vec![
        json!({"label": "CT1", "qty": 35, "ply": 1, "kind": "common", "type_text": "COMMON", "page": 2}),
        json!({"label": "CT2", "qty": 35, "ply": 1, "kind": "common", "type_text": "COMMON", "page": 3}),
        json!({"label": "GB1", "qty": 24, "ply": 1, "kind": "gable", "type_text": "GABLE", "page": 4}),
    ];
    for i in 1..=5 {
        designs.push(json!({"label": format!("FL0{i}"), "qty": 2, "ply": 1, "kind": "flat", "type_text": "FLAT", "page": 4 + i}));
    }
    json!({"doc": "sample truss layout.pdf", "pages": [{"page": 1, "trusses": trusses, "bubbles": bubbles, "text_h": 0.08}], "designs": designs})
}

/// One storey (0 to 10', its walls bearing the roof at 10') of the box with its corridor, and the
/// roof plan beside it: the roof's edge and the grid (bubbles below and left, lines across). The
/// roof's framing as given (`layout`: the truss layout read, none: the notes' spacing alone).
fn building(layout: Option<Value>) -> Session {
    building_with(layout, None)
}

/// The same with a parapet of `parapet_ft` round the roof (Q6917).
pub(crate) fn building_with(layout: Option<Value>, parapet_ft: Option<f64>) -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [1200.0, 720.0]);
    rect(&mut s, [6.0, 6.0], [1194.0, 714.0]);
    // The corridor's walls the whole length.
    rect(&mut s, [6.0, 309.0], [1194.0, 315.0]);
    rect(&mut s, [6.0, 405.0], [1194.0, 411.0]);
    layer(&mut s, "A-ROOF");
    rect(&mut s, ROOF_AT, [ROOF_AT[0] + 1200.0, ROOF_AT[1] + 720.0]);
    layer(&mut s, "S-GRID");
    for i in 0..6 {
        let x = ROOF_AT[0] + 240.0 * f64::from(i);
        s.execute("circle", &json!({"center": [x, -112.0], "radius": 12})).unwrap();
        s.execute("text", &json!({"at": [x - 3.0, -115.0], "text": (i + 1).to_string(), "height": 6})).unwrap();
        s.execute("line", &json!({"points": [[x, -100.0], [x, 830.0]]})).unwrap();
    }
    for (l, y) in [("A", 0.0), ("B", 312.0), ("C", 720.0)] {
        s.execute("circle", &json!({"center": [ROOF_AT[0] - 112.0, y], "radius": 12})).unwrap();
        s.execute("text", &json!({"at": [ROOF_AT[0] - 115.0, y - 3.0], "text": l, "height": 6})).unwrap();
        s.execute("line", &json!({"points": [[ROOF_AT[0] - 100.0, y], [ROOF_AT[0] + 1300.0, y]]})).unwrap();
    }
    let mut framing = json!({"level": "Roof", "member": "truss", "spacing_in": 24, "depth_in": 24, "spacing_status": "read", "depth_status": "read",
        "bearing_ft": 10, "source": "S-1: ROOF TRUSSES @ 24\" OC"});
    if let Some(l) = layout {
        framing["layout"] = l;
    }
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "units_per_foot": 12,
            "stack": true,
            "levels": [
                {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1500, 1000], "base": [0, 0]},
                {"name": "Roof", "elevation_ft": 10.0 + 25.5 / 12.0, "height_ft": 4, "ceiling_ft": 4, "region": ROOF_PLAN}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}],
            "exterior": {"framing": [framing], "parapets": parapet_ft.map_or_else(Vec::new, |h| vec![json!({"level": "Roof", "height_ft": h})])}
        }}),
    )
    .unwrap();
    s.execute("roof.read", &json!({"region": ROOF_PLAN, "apply": true})).unwrap();
    s
}

/// The roof's framing members: each one's tags.
fn members(s: &Session) -> Vec<Vec<String>> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("roof-framing"))
        .map(|e| e.common.xdata.iter().map(|t| t.value.clone()).collect())
        .collect()
}

fn tag<'a>(x: &'a [String], key: &str) -> Option<&'a str> {
    x.iter().find_map(|t| t.strip_prefix(&format!("{key}:")))
}

fn lf(x: &[String]) -> f64 {
    tag(x, "lf").and_then(|v| v.parse().ok()).unwrap_or(f64::NAN)
}

#[test]
fn a_roof_with_a_truss_layout_is_framed_by_the_trusses_it_draws() {
    let mut s = building(Some(layout()));
    let r = s.execute("model.build", &json!({})).unwrap();
    let m = members(&s);
    let count = |l: &str| m.iter().filter(|x| tag(x, "mark") == Some(l)).count();
    // Before the fix: 49 trusses every 2' across the roof's box, each the full 60'.
    eprintln!("roof members: {}, longest {}'", m.len(), m.iter().map(|x| lf(x)).fold(0.0, f64::max));
    assert_eq!(m.len(), 104, "{}", r["trussLayout"]);
    assert_eq!((count("CT1"), count("CT2"), count("GB1")), (35, 35, 24), "{}", r["trussLayout"]);
    assert_eq!((1..=5).map(|i| count(&format!("FL0{i}"))).collect::<Vec<_>>(), vec![2; 5]);
    // The commons and gables run 26' from the outside wall to the corridor's; the flats the 60'.
    for x in &m {
        let want = if tag(x, "mark").is_some_and(|l| l.starts_with("FL")) { 60.0 } else { 26.0 };
        assert!((lf(x) - want).abs() < 0.1, "{x:?}");
        assert!(
            x.iter().any(|t| t == "status:drawn") && x.iter().any(|t| t.starts_with("drawn_on:truss layout sample truss layout.pdf page 1")),
            "{x:?}"
        );
    }
    assert!(m.iter().filter(|x| tag(x, "mark") == Some("GB1")).all(|x| tag(x, "truss_type") == Some("gable")));
    // Laid by the roof plan's grid bubbles; every design's quantity placed; every end on a bearing
    // (the outside walls, the corridor's).
    let c = &r["trussLayout"][0];
    assert_eq!(c["grids_from"], "Roof", "{c}");
    assert!(c["pages"][0]["laid"].as_str().is_some_and(|l| l.starts_with("by ") && l.contains("grid")), "{c}");
    assert_eq!(c["qty_off"], json!([]), "{c}");
    assert_eq!(c["ends_off_bearing"], 0, "{c}");
}

#[test]
fn without_a_layout_the_trusses_span_between_the_bearing_walls_not_across_the_roof() {
    let mut s = building(None);
    s.execute("model.build", &json!({})).unwrap();
    let m = members(&s);
    let longest = m.iter().map(|x| lf(x)).fold(0.0, f64::max);
    eprintln!("roof members: {}, longest {longest}'", m.len());
    // Each line every 2' cut at the corridor's walls: 26', 8' and 26', none the 60' across.
    assert!(longest <= 26.5, "{longest}");
    assert!(m.len() >= 3 * 45, "{}", m.len());
    assert!(
        m.iter().all(|x| x.iter().any(|t| t.starts_with("basis:S-ROOF-FRAMING") && t.contains("spanning between its bearings"))),
        "{:?}",
        m.first()
    );
}
