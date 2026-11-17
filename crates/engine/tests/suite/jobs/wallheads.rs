//! Q6768 fix-wall-framing-through-floor-joists: a wall's framing stops directly under the floor
//! or roof framing over it (platform framing), not at the head its finish is drawn to. A made-up
//! two-storey wood building, 10' floor to floor: 16" I-joists at 24" across the 24' span bearing
//! on the long exterior walls and a rated demising wall down the middle (drawn to its 8'-6"
//! ceiling, short of the joists it carries), a partition to the deck part way across the floor, across the joists, a
//! partition to the deck along them, trusses over the top storey. No stud or plate runs into a
//! joist, rim or truss; the bearing walls' plates sit under the members they carry; a partition
//! stopped at a ceiling keeps its head.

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

/// Exterior and interior wall thickness, inches.
const T: f64 = 7.0;
const C: f64 = 4.5;
/// The demising wall's centreline (y), the short deck partition's (y), the long one's (x).
const DEMISING: f64 = 144.0;
const SHORT: f64 = 60.0;
const ALONG: f64 = 250.0;

/// A wall drawn as its two faces about centreline `a`–`b` (axis-aligned), `t` thick.
fn pair(s: &mut Session, a: [f64; 2], b: [f64; 2], t: f64) {
    let along_x = (b[1] - a[1]).abs() < 1e-9;
    for d in [-t / 2.0, t / 2.0] {
        if along_x {
            line(s, [a[0], a[1] + d], [b[0], b[1] + d]);
        } else {
            line(s, [a[0] + d, a[1]], [b[0] + d, b[1]]);
        }
    }
}

/// The interior walls of the storey at `ox` (spec walls, their types).
fn interior(ox: f64, level: &str) -> Vec<Value> {
    vec![
        json!({"level": level, "a": [ox + T, DEMISING], "b": [ox + 480.0 - T, DEMISING], "wall_type": "B1"}),
        json!({"level": level, "a": [ox + T, SHORT], "b": [ox + 200.0, SHORT], "wall_type": "D1"}),
        json!({"level": level, "a": [ox + ALONG, T], "b": [ox + ALONG, DEMISING - C / 2.0], "wall_type": "D1"}),
    ]
}

/// One 40' x 24' storey at `ox`.
fn storey(s: &mut Session, ox: f64) {
    layer(s, "A-WALL");
    rect(s, [ox, 0.0], [ox + 480.0, 288.0]);
    rect(s, [ox + T, T], [ox + 480.0 - T, 288.0 - T]);
    layer(s, "A-WALL-INT");
    pair(s, [ox + T, DEMISING], [ox + 480.0 - T, DEMISING], C);
    pair(s, [ox + T, SHORT], [ox + 200.0, SHORT], C);
    pair(s, [ox + ALONG, T], [ox + ALONG, DEMISING - C / 2.0], C);
}

fn wood(desc: &str, tag: &str, height: Option<&str>, external: bool, stud: &str, depth: f64) -> Value {
    let mut a = json!({
        "tag": tag, "description": desc, "external": external, "source": format!("sample legend, mark {tag}"),
        "layers": [
            {"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board", "side": "side1"},
            {"material": format!("{stud} wood studs @ 16\" o.c."), "thickness_in": depth, "category": "framing", "side": "core"},
            {"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board", "side": "side2"}
        ]
    });
    if let Some(h) = height {
        a["height"] = json!(h);
    }
    a
}

fn building() -> (Session, Value) {
    let mut s = Session::new();
    storey(&mut s, 0.0);
    storey(&mut s, 2000.0);
    let mut walls = interior(0.0, "1");
    walls.extend(interior(2000.0, "2"));
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "stack": true,
        "levels": [
            {"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 8.5, "region": [-100, -100, 1000, 1000]},
            {"name": "2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 8.5, "region": [1900, -100, 3000, 1000]}
        ],
        "layers": [
            {"layer": "A-WALL", "role": "wall", "wall_type": "X1"},
            {"layer": "A-WALL-INT", "role": "wall", "wall_type": "D1"}
        ],
        "wall_types": [
            {"name": "X1", "thickness_in": T, "from": "pairs", "assembly": wood("EXTERIOR BEARING WALL", "X1", None, true, "2x6", 5.5)},
            {"name": "B1", "thickness_in": C, "from": "pairs", "assembly": wood("1 HOUR RATED DEMISING WALL TO RATED CEILING", "B1", Some("ceiling"), false, "2x4", 3.5)},
            {"name": "D1", "thickness_in": C, "from": "pairs", "assembly": wood("NON-BEARING PARTITION TO UNDERSIDE OF DECK", "D1", Some("deck"), false, "2x4", 3.5)}
        ],
        "walls": walls,
        "floor_framing": [{"level": "2", "member": "joist", "spacing_in": 24.0, "depth_in": 16.0, "spacing_status": "read", "depth_status": "read",
                           "source": "S-2: 16\" I-JOISTS @ 24\" OC TYP."}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    // The roof trusses from their submittal.
    let dir = std::env::temp_dir().join(format!("cadaddy-wallheads-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Sample Roof Trusses.txt"), "Truss: T1\nQty: 21\nSpacing: 24.0 \"\n").unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    let b = s.execute("bim.atoms.build", &json!({})).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (s, b)
}

type Bx = ([f64; 3], [f64; 3]);

/// The made pieces of `kind` on `level`: their boxes and handles.
fn atoms(s: &Session, kind: &str, level: &str) -> Vec<(Bx, String)> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{kind}")))
        .filter(|e| e.common.xdata.get(2).is_some_and(|t| t.value == level))
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            lo[0].is_finite().then(|| ((lo, hi), e.handle.hex()))
        })
        .collect()
}

/// Whether two boxes overlap by more than 0.05" on every axis.
fn into(a: &Bx, b: &Bx) -> bool {
    (0..3).all(|i| a.1[i].min(b.1[i]) - a.0[i].max(b.0[i]) > 0.05)
}

/// The top plates of the wall whose centreline is at `at` across `axis` (0: x, 1: y): their tops.
fn plate_tops(plates: &[(Bx, String)], axis: usize, at: f64) -> Vec<f64> {
    plates.iter().filter(|(b, _)| ((b.0[axis] + b.1[axis]) / 2.0 - at).abs() < 3.0).map(|(b, _)| b.1[2]).collect()
}

#[test]
fn wall_framing_stops_under_the_floor_and_roof_framing_over_it() {
    let (s, b) = building();
    let mut members: Vec<(Bx, String)> = Vec::new();
    for k in ["joist", "rim", "truss"] {
        for l in ["1", "2"] {
            members.extend(atoms(&s, k, l));
        }
    }
    let joists = atoms(&s, "joist", "2");
    let trusses = atoms(&s, "truss", "2");
    assert!(!joists.is_empty() && !trusses.is_empty(), "the floor and roof are framed: {b}");
    let joist_bottom = joists.iter().map(|(x, _)| x.0[2]).fold(f64::INFINITY, f64::min);
    let joist_top = joists.iter().map(|(x, _)| x.1[2]).fold(f64::NEG_INFINITY, f64::max);
    let truss_bottom = trusses.iter().map(|(x, _)| x.0[2]).fold(f64::INFINITY, f64::min);
    assert!((joist_top - joist_bottom - 16.0).abs() < 1e-6, "16\" joists: {joist_bottom}..{joist_top}");

    // No stud or plate runs into a joist, rim or truss.
    for level in ["1", "2"] {
        for kind in ["stud", "plate"] {
            let pieces = atoms(&s, kind, level);
            assert!(!pieces.is_empty(), "level {level} has {kind}s");
            let bad: Vec<&(Bx, String)> = pieces.iter().filter(|(p, _)| members.iter().any(|(m, _)| into(p, m))).collect();
            assert!(bad.is_empty(), "level {level}: {} {kind}s run into the framing over them, e.g. {:?}", bad.len(), bad.first());
        }
    }
    let checks = &b["checks"]["wallTops"];
    assert_eq!(checks["studsIntoFraming"], json!(0), "{checks}");
    assert_eq!(checks["platesIntoFraming"], json!(0), "{checks}");
    // The walls as drawn did run into it (the design heads), and are said to.
    assert!(checks["wallBodiesIntoFraming"].as_u64().unwrap_or(0) > 0, "{checks}");
    assert!(checks["loweredUnderFraming"].as_u64().unwrap_or(0) > 0, "{checks}");
    assert!(checks["raisedToFraming"].as_u64().unwrap_or(0) > 0, "{checks}");

    // Level 1's bearing walls: the demising wall drawn to its 8'-6" ceiling goes up to the joists
    // it carries; the long exterior walls the joists bear on stop under them (within 1/8").
    let plates1 = atoms(&s, "plate", "1");
    for (axis, at, what) in [(1, DEMISING, "demising wall"), (1, T / 2.0, "south wall"), (1, 288.0 - T / 2.0, "north wall")] {
        let tops = plate_tops(&plates1, axis, at);
        let top = tops.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!((top - joist_bottom).abs() <= 0.125, "{what}: plate top {top}, joists' bottom {joist_bottom}");
    }
    // The partition along the joists: under the floor sheathing, or under a joist over it.
    let along = plate_tops(&plates1, 0, ALONG);
    let top = along.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!((top - joist_top).abs() <= 0.125 || (top - joist_bottom).abs() <= 0.125, "partition along the joists: {top}");
    // The short partition to the deck across them: under them.
    let short = plate_tops(&plates1, 1, SHORT);
    let top = short.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let seen: std::collections::BTreeSet<(i64, i64, i64)> = plates1
        .iter()
        .map(|(b, _)| (((b.0[0] + b.1[0]) / 2.0).round() as i64, ((b.0[1] + b.1[1]) / 2.0).round() as i64, b.1[2].round() as i64))
        .collect();
    assert!((top - joist_bottom).abs() <= 0.125, "deck partition across the joists: {top}; plates {seen:?}");

    // The top storey: the exterior walls go up to the trusses' bearing; the demising wall to its
    // ceiling keeps its head under the trusses that only cross it.
    let plates2 = atoms(&s, "plate", "2");
    for (axis, at, what) in [(1, T / 2.0, "south wall"), (1, 288.0 - T / 2.0, "north wall")] {
        let top = plate_tops(&plates2, axis, at).into_iter().fold(f64::NEG_INFINITY, f64::max);
        assert!((top - truss_bottom).abs() <= 0.125, "top storey {what}: plate top {top}, trusses' bearing {truss_bottom}");
    }
    let top = plate_tops(&plates2, 1, DEMISING).into_iter().fold(f64::NEG_INFINITY, f64::max);
    assert!(top < truss_bottom - 12.0, "the ceiling-headed wall under the trusses keeps its head: {top} vs {truss_bottom}");

    // A plate framed off its drawn head keeps the design value beside the corrected one, and why.
    let (_, h) =
        plates1.iter().filter(|(b, _)| ((b.0[1] + b.1[1]) / 2.0 - DEMISING).abs() < 3.0).max_by(|x, y| x.0.1[2].total_cmp(&y.0.1[2])).unwrap();
    let mut s = s;
    let el = s.execute("bim.props.get", &json!({"handle": h})).unwrap().to_string();
    assert!(el.contains("design_top_in") && el.contains("top_by") && el.contains("carries them"), "{el}");
    assert!(el.contains("platform framing"), "the rule it was framed by: {el}");
}
