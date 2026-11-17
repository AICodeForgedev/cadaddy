//! Q6754 fix-girder-bearing-stud-pack: where a girder truss bears on a stud wall, the wall's stud
//! layout stands a stud pack centred under the bearing (as many studs as the bearing detail, else
//! the girder's design, else one a ply), in place of the layout studs there; the pack continues
//! down through the storeys under it when the detail says so, else that is left to the engineer.
//!
//! The made-up building: a 40' x 30' box of 2x6 stud walls (16" o.c.) under a trussed roof. The
//! truss layout (page inches at 1/8" = 1'): common trusses every 2' across the 30', and two
//! 2-ply girders at 11' and 29' from the west wall, each bearing on the south and north walls.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::props::{self, Prop};
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

/// The building's size (inches, 12 units a foot), the girders' places (feet from the west wall).
const W: f64 = 480.0;
const D: f64 = 360.0;
const GIRDERS_FT: [f64; 2] = [11.0, 29.0];
/// Where the roof plan is drawn, and each storey's plan.
const ROOF_AT: [f64; 2] = [3000.0, 0.0];

/// The truss layout as read (page inches): commons every 2', the girders G1 and G2, the grid
/// bubbles 1-3 (x every 20') and A, B (y 0 and 30'); the designs (`designs`: the girders' rows).
fn layout(g1: Value, g2: Value) -> Value {
    let s = 1.0 / 8.0;
    let p = |x: f64, y: f64| [2.0 + x * s, 2.0 + y * s];
    let mut trusses = Vec::new();
    let mut x = 1.0;
    while x <= 39.0 + 1e-9 {
        if GIRDERS_FT.iter().all(|g| (g - x).abs() > 1.5) {
            trusses.push(json!({"label": "CT1", "a": p(x, 0.0), "b": p(x, 30.0), "labelled": true}));
        }
        x += 2.0;
    }
    for (l, g) in ["G1", "G2"].iter().zip(GIRDERS_FT) {
        trusses.push(json!({"label": l, "a": p(g, 0.0), "b": p(g, 30.0), "labelled": true}));
    }
    let mut bubbles = Vec::new();
    for i in 0..3 {
        bubbles.push(json!({"label": (i + 1).to_string(), "at": [p(20.0 * f64::from(i), 0.0)[0], 1.0], "vertical": true}));
    }
    for (l, y) in [("A", 0.0), ("B", 30.0)] {
        bubbles.push(json!({"label": l, "at": [1.0, p(0.0, y)[1]], "vertical": false}));
    }
    let commons = trusses.iter().filter(|t| t["label"] == "CT1").count();
    let designs = vec![json!({"label": "CT1", "qty": commons, "ply": 1, "kind": "common", "type_text": "COMMON", "page": 2}), g1, g2];
    json!({"doc": "sample truss layout.pdf", "pages": [{"page": 1, "trusses": trusses, "bubbles": bubbles, "text_h": 0.08}], "designs": designs})
}

fn girder(label: &str, extra: Value) -> Value {
    let mut d = json!({"label": label, "qty": 1, "ply": 2, "kind": "girder", "type_text": "GIRDER", "page": 3});
    if let Some(o) = extra.as_object() {
        for (k, v) in o {
            d[k] = v.clone();
        }
    }
    d
}

/// A storey's walls drawn at `dx`: the outside walls as two outlines 6" apart.
fn storey(s: &mut Session, dx: f64) {
    layer(s, "A-WALL");
    rect(s, [dx, 0.0], [dx + W, D]);
    rect(s, [dx + 6.0, 6.0], [dx + W - 6.0, D - 6.0]);
}

/// `storeys` storeys of 2x6 stud walls (each 10') under the trussed roof; the documents' facts
/// (`facts`: a bearing detail read off the structural sheets) and the girders' designs.
fn building(storeys: usize, facts: Value, g1: Value, g2: Value) -> (Session, Value) {
    let mut s = Session::new();
    let mut levels = Vec::new();
    for i in 0..storeys {
        let dx = 1000.0 * i as f64;
        storey(&mut s, dx);
        levels.push(json!({"name": format!("Level {}", i + 1), "elevation_ft": 10.0 * i as f64, "height_ft": 10, "ceiling_ft": 9,
            "region": [dx - 100.0, -100.0, dx + 700.0, 600.0], "base": [dx, 0.0]}));
    }
    layer(&mut s, "A-ROOF");
    rect(&mut s, ROOF_AT, [ROOF_AT[0] + W, ROOF_AT[1] + D]);
    layer(&mut s, "S-GRID");
    for i in 0..3 {
        let x = ROOF_AT[0] + 240.0 * f64::from(i);
        s.execute("circle", &json!({"center": [x, -112.0], "radius": 12})).unwrap();
        s.execute("text", &json!({"at": [x - 3.0, -115.0], "text": (i + 1).to_string(), "height": 6})).unwrap();
        s.execute("line", &json!({"points": [[x, -100.0], [x, 460.0]]})).unwrap();
    }
    for (l, y) in [("A", 0.0), ("B", D)] {
        s.execute("circle", &json!({"center": [ROOF_AT[0] - 112.0, y], "radius": 12})).unwrap();
        s.execute("text", &json!({"at": [ROOF_AT[0] - 115.0, y - 3.0], "text": l, "height": 6})).unwrap();
        s.execute("line", &json!({"points": [[ROOF_AT[0] - 100.0, y], [ROOF_AT[0] + 580.0, y]]})).unwrap();
    }
    let top = 10.0 * storeys as f64;
    levels.push(json!({"name": "Roof", "elevation_ft": top + 25.5 / 12.0, "height_ft": 4, "ceiling_ft": 4,
        "region": [ROOF_AT[0] - 300.0, -300.0, ROOF_AT[0] + 700.0, 600.0]}));
    let framing = json!({"level": "Roof", "member": "truss", "spacing_in": 24, "depth_in": 24, "spacing_status": "read", "depth_status": "read",
        "bearing_ft": top, "source": "S-1: ROOF TRUSSES @ 24\" OC", "layout": layout(g1, g2)});
    let wall = json!({
        "tag": "X1", "description": "EXTERIOR WALL", "source": "sample legend, mark X1",
        "layers": [
            {"material": "2x6 wood studs @ 16\" o.c.", "thickness_in": 5.5, "category": "framing", "side": "core"},
            {"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board", "side": "side2"}
        ]
    });
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "units_per_foot": 12,
            "stack": true,
            "levels": levels,
            "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
            "wall_types": [{"name": "X1", "thickness_in": 6, "from": "pairs", "assembly": wall}],
            "exterior": {"framing": [framing]},
            "trades": {"facts": facts}
        }}),
    )
    .unwrap();
    s.execute("roof.read", &json!({"region": [ROOF_AT[0] - 300.0, -300.0, ROOF_AT[0] + 700.0, 600.0], "apply": true})).unwrap();
    let built = s.execute("model.build", &json!({})).unwrap();
    (s, built)
}

/// The structural sheet's girder bearing detail, as the job stores it (the trades' facts).
fn detail(continuous: bool) -> Value {
    let quote = if continuous {
        "TYPICAL GIRDER TRUSS BEARING: (3) 2X6 STUD PACK CONT. TO FOUNDATION"
    } else {
        "TYPICAL GIRDER TRUSS BEARING: (3) 2X6 STUD PACK"
    };
    let mut f = vec![
        json!({"trade": "framing", "key": "framing.girder_bearing_studs", "value": "(3) stud pack", "number": 3, "source": "sheet S-501", "quote": quote}),
    ];
    if continuous {
        f.push(json!({"trade": "framing", "key": "framing.girder_pack_continuous", "value": "continues down to the foundation", "number": 1, "source": "sheet S-501", "quote": quote}));
    }
    Value::Array(f)
}

/// A stud: its centre (plan) and properties.
struct Stud {
    c: [f64; 2],
    props: props::Props,
}

fn studs(s: &Session, level: &str) -> Vec<Stud> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:stud") && e.common.xdata.iter().any(|t| t.value == level))
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            Some(Stud { c: [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0], props: props::read(&e.common.xdata) })
        })
        .collect()
}

fn prop(st: &Stud, k: &str) -> String {
    st.props.get(k).map(Prop::text).unwrap_or_default()
}

/// The girders as built: each one's x (its centreline, model units) and its ends' y.
fn girders(s: &Session) -> Vec<(String, f64, f64, f64)> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("roof-framing"))
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "ply:2"))
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let mark = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("mark:")).unwrap_or_default().to_string();
            let (x0, x1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.x), b.max(v.x)));
            let (y0, y1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.y), b.max(v.y)));
            Some((mark, (x0 + x1) / 2.0, y0, y1))
        })
        .collect()
}

/// At each girder's ends: the pack studs of `level`'s south or north wall under it (centres
/// along x), and the other studs of that wall within a stud of the pack.
fn packs_under(s: &Session, level: &str) -> Vec<(String, Vec<f64>, Vec<f64>, Vec<String>)> {
    let st = studs(s, level);
    let mut out = Vec::new();
    for (mark, gx, y0, y1) in girders(s) {
        for y in [y0, y1] {
            // The wall the end bears on: its studs within a foot of the end across the wall.
            let wall: Vec<&Stud> = st.iter().filter(|t| (t.c[1] - y).abs() < 12.0 && (t.c[0] - gx).abs() < 60.0).collect();
            let pack: Vec<f64> = wall.iter().filter(|t| prop(t, "role") == "pack").map(|t| t.c[0]).collect();
            let (lo, hi) = pack.iter().fold((gx, gx), |(a, b), x| (a.min(*x), b.max(*x)));
            let others: Vec<f64> =
                wall.iter().filter(|t| prop(t, "role") != "pack" && t.c[0] > lo - 1.5 + 0.01 && t.c[0] < hi + 1.5 - 0.01).map(|t| t.c[0]).collect();
            let why: Vec<String> =
                wall.iter().filter(|t| prop(t, "role") == "pack").map(|t| format!("{} | {}", prop(t, "pack_basis"), prop(t, "carries"))).collect();
            out.push((format!("{mark} at y {y:.0} gx {gx:.1}"), pack, others, why));
        }
    }
    out
}

fn short(v: &Value) -> String {
    json!({"tradeNotes": v["tradeNotes"], "tradesMissing": v["tradesMissing"], "trussLayout": v["trussLayout"]}).to_string()
}

#[test]
fn a_girder_bearing_on_a_stud_wall_stands_on_the_details_stud_pack() {
    let (s, built) = building(1, detail(false), girder("G1", json!({})), girder("G2", json!({})));
    assert_eq!(girders(&s).len(), 2, "{}", short(&built));
    let at = packs_under(&s, "Level 1");
    eprintln!("packs: {:?}", at.iter().map(|(w, p, o, _)| (w, p, o)).collect::<Vec<_>>());
    assert_eq!(at.len(), 4, "{}", short(&built));
    // Before the fix: no girder bearing has a pack (the 16" layout only).
    let packed = at.iter().filter(|(_, p, _, _)| p.len() == 3).count();
    eprintln!("girder bearings on stud walls with a 3-stud pack: {packed} of {}", at.len());
    for (w, pack, others, why) in &at {
        assert_eq!(pack.len(), 3, "{w}: {pack:?} {}", short(&built));
        // Centred under the girder, stud against stud.
        let gx: f64 = w.rsplit("gx ").next().and_then(|v| v.parse().ok()).unwrap_or(f64::NAN);
        let mut p = pack.clone();
        p.sort_by(f64::total_cmp);
        assert!(((p[0] + p[2]) / 2.0 - gx).abs() < 0.1, "{w}: {p:?}");
        assert!(p.windows(2).all(|x| (x[1] - x[0] - 1.5).abs() < 0.01), "{w}: {p:?}");
        // No layout stud stands in the pack.
        assert!(others.is_empty(), "{w}: layout studs in the pack {others:?}");
        // Why: the detail, what it carries.
        assert!(why.iter().all(|y| y.contains("bearing detail") && y.contains("S-501") && y.contains("girder truss")), "{why:?}");
    }
    let notes = built["tradeNotes"].to_string();
    assert!(notes.contains("girder truss bearings: 4 on walls, 4 on stud walls"), "{notes}");
}

#[test]
fn without_a_detail_the_girders_design_sizes_its_pack_else_one_stud_a_ply_for_the_engineer() {
    // G1's design needs 4 1/2" of bearing (three 2x studs); G2's gives nothing.
    let (s, built) = building(1, json!([]), girder("G1", json!({"bearing_in": 4.5})), girder("G2", json!({})));
    let at = packs_under(&s, "Level 1");
    eprintln!("packs: {:?}", at.iter().map(|(w, p, o, _)| (w, p, o)).collect::<Vec<_>>());
    assert_eq!(at.len(), 4, "{}", short(&built));
    for (w, pack, others, why) in &at {
        let want = if w.starts_with("G1") { 3 } else { 2 };
        assert_eq!(pack.len(), want, "{w}: {pack:?} {why:?}");
        assert!(others.is_empty(), "{w}: {others:?}");
        if w.starts_with("G1") {
            assert!(why.iter().all(|y| y.contains("bearing width 4.5\"")), "{why:?}");
        } else {
            assert!(why.iter().all(|y| y.contains("a stud under each ply")), "{why:?}");
        }
    }
    // The inferred packs are left to the engineer to confirm.
    assert!(built["tradesMissing"]["girder bearing detail"].as_str().is_some_and(|m| m.starts_with("2 girder truss bearings")), "{}", short(&built));
    // A design that needs more than the detail gives corrects it, the detail's count beside it.
    let (s, built) = building(1, detail(false), girder("G1", json!({"bearing_in": 6.0})), girder("G2", json!({})));
    let st = studs(&s, "Level 1");
    let g1: Vec<&Stud> = st.iter().filter(|t| prop(t, "role") == "pack" && prop(t, "carries").contains("G1")).collect();
    assert_eq!(g1.len(), 8, "two bearings of four studs: {}", short(&built));
    assert!(g1.iter().all(|t| prop(t, "pack_detail_studs") == "3" && prop(t, "pack_studs") == "4"), "{:?}", g1.first().map(|t| &t.props));
}

#[test]
fn a_pack_continues_down_through_the_storeys_when_the_detail_says_so() {
    let (s, built) = building(2, detail(true), girder("G1", json!({})), girder("G2", json!({})));
    let top = packs_under(&s, "Level 2");
    let below = packs_under(&s, "Level 1");
    eprintln!("level 2 packs: {:?}", top.iter().map(|(w, p, _, _)| (w, p)).collect::<Vec<_>>());
    eprintln!("level 1 packs: {:?}", below.iter().map(|(w, p, _, _)| (w, p)).collect::<Vec<_>>());
    assert!(top.iter().all(|(_, p, o, _)| p.len() == 3 && o.is_empty()), "{}", short(&built));
    assert!(below.iter().all(|(_, p, o, _)| p.len() == 3 && o.is_empty()), "{}", short(&built));
    let st = studs(&s, "Level 1");
    assert!(st.iter().filter(|t| prop(t, "role") == "pack").all(|t| prop(t, "carries_from").contains("Level 2")));
    // A detail silent on it: the top storey's pack only, the rest left to the engineer.
    let (s, built) = building(2, detail(false), girder("G1", json!({})), girder("G2", json!({})));
    assert!(packs_under(&s, "Level 1").iter().all(|(_, p, _, _)| p.is_empty()));
    assert!(packs_under(&s, "Level 2").iter().all(|(_, p, _, _)| p.len() == 3));
    assert!(
        built["tradesMissing"]["girder point loads below"].as_str().is_some_and(|m| m.starts_with("4 girder truss bearings")),
        "{}",
        short(&built)
    );
}
