//! Walls drawn as their type's heavy outline with thin layer lines inside (Q6764): a print
//! outlines each wall with two heavy lines its type's total thickness apart and draws the
//! layers' lines (a stud's faces, a resilient channel) thin between them. The wall is built to
//! the heavy lines, its type's layers each at their own size (a 2x6 is 5½"), never a heavy line
//! paired with a thin one and the layers squeezed into that.

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn pen(s: &mut Session, mm: f64) {
    s.execute("lweight", &json!({"lineweight": mm})).unwrap();
}

/// A layer of a wall type's legend.
fn layer(material: &str, t: f64, side: &str, category: &str) -> Value {
    json!({"material": material, "thickness_in": t, "side": side, "category": category})
}

/// The made-up wall types: (name, layers side 1 to side 2).
fn types() -> Vec<(&'static str, Vec<(&'static str, f64, &'static str, &'static str)>)> {
    vec![
        (
            "X",
            vec![
                ("1/2\" wood structural panel sheathing", 0.5, "side1", "sheathing"),
                ("2x6 wood studs @ 16\" o.c.", 5.5, "core", "framing"),
                ("5/8\" gypsum board", 0.625, "side2", "board"),
            ],
        ),
        (
            "P7",
            vec![
                ("5/8\" gypsum board", 0.625, "side1", "board"),
                ("1/2\" resilient channel @ 24\" o.c.", 0.5, "side1", "furring"),
                ("2x6 wood studs @ 16\" o.c.", 5.5, "core", "framing"),
                ("5/8\" gypsum board", 0.625, "side2", "board"),
            ],
        ),
        (
            "P6",
            vec![
                ("5/8\" gypsum board", 0.625, "side1", "board"),
                ("2x6 wood studs @ 16\" o.c.", 5.5, "core", "framing"),
                ("5/8\" gypsum board", 0.625, "side2", "board"),
            ],
        ),
        (
            "P4",
            vec![
                ("5/8\" gypsum board", 0.625, "side1", "board"),
                ("2x4 wood studs @ 16\" o.c.", 3.5, "core", "framing"),
                ("5/8\" gypsum board", 0.625, "side2", "board"),
            ],
        ),
    ]
}

fn total(name: &str) -> f64 {
    types().into_iter().find(|t| t.0 == name).map_or(0.0, |t| t.1.iter().map(|l| l.1).sum())
}

/// Where each layer of a type ends, from side 1's face (the thin lines a print draws inside).
fn layer_lines(name: &str) -> Vec<f64> {
    let layers = types().into_iter().find(|t| t.0 == name).map(|t| t.1).unwrap_or_default();
    let mut at = 0.0;
    let mut out = Vec::new();
    for l in layers.iter().take(layers.len().saturating_sub(1)) {
        at += l.1;
        out.push(at);
    }
    out
}

/// The building's 50' x 24' outside wall and its partitions: (side 1's face x, type).
const W: f64 = 600.0;
const H: f64 = 288.0;
const PARTITIONS: [(f64, &str); 4] = [(120.0, "P7"), (240.0, "P6"), (360.0, "P4"), (480.0, "P7")];

/// The plan: every wall outlined in a heavy pen (0.50 mm), its layer lines thin (0.18 mm) on
/// the same layer, as a print draws them.
fn plan(s: &mut Session, thin_lines: bool) {
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    let t = total("X");
    let rect = |s: &mut Session, i: f64| {
        line(s, [i, i], [W - i, i]);
        line(s, [W - i, i], [W - i, H - i]);
        line(s, [W - i, H - i], [i, H - i]);
        line(s, [i, H - i], [i, i]);
    };
    pen(s, 0.5);
    rect(s, 0.0);
    rect(s, t);
    if thin_lines {
        pen(s, 0.18);
        for d in layer_lines("X") {
            rect(s, d);
        }
    }
    for (x, ty) in PARTITIONS {
        pen(s, 0.5);
        for d in [0.0, total(ty)] {
            line(s, [x + d, t], [x + d, H - t]);
        }
        if thin_lines {
            pen(s, 0.18);
            for d in layer_lines(ty) {
                line(s, [x + d, t], [x + d, H - t]);
            }
        }
    }
}

fn build(thin_lines: bool) -> (Session, Value) {
    let mut s = Session::new();
    plan(&mut s, thin_lines);
    let wall_types: Vec<Value> = types()
        .into_iter()
        .map(|(name, layers)| {
            let layers: Vec<Value> = layers.iter().map(|l| layer(l.0, l.1, l.2, l.3)).collect();
            json!({"name": name, "thickness_in": total(name), "from": "pairs", "assembly": {"tag": name, "layers": layers, "external": name == "X"}})
        })
        .collect();
    let marks: Vec<Value> = PARTITIONS
        .iter()
        .map(|(x, ty)| json!({"level": "1", "a": [x + total(ty) / 2.0, 30.0], "b": [x + total(ty) / 2.0, H - 30.0], "wall_type": ty}))
        .collect();
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 800, 500]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X"}],
        "wall_types": wall_types,
        "walls": marks
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    (s, r)
}

/// The x extent of a mesh entity's vertices.
fn x_extent(e: &cadaddy_doc::Entity) -> Option<(f64, f64)> {
    let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
    let lo = m.vertices.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
    let hi = m.vertices.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

/// Whether a mesh entity's middle (in y) is inside the building, clear of its outside walls.
fn inside(e: &cadaddy_doc::Entity) -> bool {
    let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return false };
    let lo = m.vertices.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
    let hi = m.vertices.iter().map(|v| v.y).fold(f64::NEG_INFINITY, f64::max);
    let mid = (lo + hi) / 2.0;
    mid > 24.0 && mid < H - 24.0
}

fn has_tag(e: &cadaddy_doc::Entity, tag: &str) -> bool {
    e.common.xdata.iter().any(|t| t.value == tag)
}

/// Per partition: its built faces (x), and its studs' depths.
fn measured(s: &Session) -> Vec<(f64, &'static str, Option<(f64, f64)>, Vec<f64>)> {
    let d = s.doc().unwrap();
    PARTITIONS
        .iter()
        .map(|&(x, ty)| {
            let t = total(ty);
            let near = |lo: f64, hi: f64| lo > x - 3.0 && hi < x + t + 3.0;
            let wall = d
                .model
                .iter()
                .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("wall"))
                .filter_map(|e| x_extent(e))
                .find(|(lo, hi)| near(*lo, *hi));
            let studs: Vec<f64> = d
                .model
                .iter()
                .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("atom") && has_tag(e, "part:atom:stud") && inside(e))
                .filter_map(|e| x_extent(e))
                .filter(|(lo, hi)| near(*lo, *hi))
                .map(|(lo, hi)| hi - lo)
                .collect();
            (x, ty, wall, studs)
        })
        .collect()
}

/// The check: (walls at their legend's thickness ±⅛", walls with both faces within ½" of the
/// heavy lines, studs at their true depth ±1/16", studs).
fn score(m: &[(f64, &'static str, Option<(f64, f64)>, Vec<f64>)]) -> (usize, usize, usize, usize) {
    let (mut thick, mut faces, mut studs_ok, mut studs) = (0, 0, 0, 0);
    for (x, ty, wall, depths) in m {
        let t = total(ty);
        if let Some((lo, hi)) = wall {
            thick += usize::from((hi - lo - t).abs() <= 0.125);
            faces += usize::from((lo - x).abs() <= 0.5 && (hi - (x + t)).abs() <= 0.5);
        }
        let depth = if *ty == "P4" { 3.5 } else { 5.5 };
        studs += depths.len();
        studs_ok += depths.iter().filter(|d| (*d - depth).abs() <= 1.0 / 16.0).count();
    }
    (thick, faces, studs_ok, studs)
}

#[test]
fn walls_drawn_with_thin_layer_lines_are_built_to_their_heavy_outline_and_true_layers() {
    let (s, r) = build(true);
    let m = measured(&s);
    let (thick, faces, studs_ok, studs) = score(&m);
    eprintln!(
        "Q6764 check: {thick}/4 partitions at legend thickness, {faces}/4 with both faces on the heavy lines, {studs_ok}/{studs} studs at true depth; {m:?}"
    );
    assert!(m.iter().all(|p| p.2.is_some()), "every partition built: {m:?} {}", r["notes"]);
    assert_eq!((thick, faces), (4, 4), "{m:?} {}", r["notes"]);
    assert!(studs > 0 && studs_ok == studs, "{m:?}");
    // The same plan with no layer lines drawn builds the same walls.
    let (s, _) = build(false);
    let plain = measured(&s);
    assert_eq!(score(&plain).0, 4, "{plain:?}");
    for (a, b) in m.iter().zip(&plain) {
        let (Some(wa), Some(wb)) = (a.2, b.2) else { continue };
        assert!((wa.0 - wb.0).abs() < 0.01 && (wa.1 - wb.1).abs() < 0.01, "{a:?} {b:?}");
    }
}
