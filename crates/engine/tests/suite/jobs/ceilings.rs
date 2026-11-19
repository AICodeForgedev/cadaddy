//! Ceilings from a synthetic reflected ceiling plan: the office's 2×4 grid at 9'-0", the
//! corridor's gypsum ceiling at 8'-0" with a 7'-0" soffit, a 2×4 light and a diffuser centred in
//! their tiles; the RCP lined up with the floor plan; built into the model.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{EntityKind, Mesh};
use serde_json::json;

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn text(s: &mut Session, at: [f64; 2], t: &str) {
    s.execute("text", &json!({"at": at, "text": t, "height": 6})).unwrap();
}

/// A block of a `w` × `h` rectangle centred on its base, inserted at `at`.
fn block(s: &mut Session, name: &str, w: f64, h: f64, at: [f64; 2]) {
    if s.doc().unwrap().block(name).is_none() {
        let before: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
        rect(s, [-w / 2.0, -h / 2.0], [w / 2.0, h / 2.0]);
        let hs: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).filter(|h| !before.contains(h)).collect();
        s.execute("block", &json!({"name": name, "base": [0, 0], "handles": hs, "keep": "delete"})).unwrap();
    }
    s.execute("insert", &json!({"name": name, "at": at})).unwrap();
}

/// The walls: a 40' × 20' box, OFFICE west and CORRIDOR east of a 12" wall, at `dy`.
fn walls(s: &mut Session, dy: f64) {
    layer(s, "A-WALL");
    rect(s, [0.0, dy], [480.0, dy + 240.0]);
    rect(s, [6.0, dy + 6.0], [234.0, dy + 234.0]);
    rect(s, [246.0, dy + 6.0], [474.0, dy + 234.0]);
}

/// R = where the RCP is drawn (1500" above the plan).
const R: f64 = 1500.0;

fn drawing() -> Session {
    drawing_tagged(["OFFICE", "CORRIDOR"], json!([{"name": "Office"}, {"name": "Corridor"}]))
}

/// [`drawing`] with the rooms tagged `tags` (west, east) and the spec's `rooms`.
fn drawing_tagged(tags: [&str; 2], rooms: serde_json::Value) -> Session {
    let mut s = Session::new();
    walls(&mut s, 0.0);
    layer(&mut s, "A-AREA-IDEN");
    text(&mut s, [100.0, 120.0], tags[0]);
    text(&mut s, [340.0, 120.0], tags[1]);
    // The RCP.
    walls(&mut s, R);
    layer(&mut s, "A-CLNG-GRID");
    for i in 1..=9 {
        let x = 24.0 * f64::from(i);
        line(&mut s, [x, R + 6.0], [x, R + 234.0]);
    }
    for i in 0..4 {
        let y = R + 54.0 + 48.0 * f64::from(i);
        line(&mut s, [6.0, y], [234.0, y]);
    }
    layer(&mut s, "A-CLNG-NOTE");
    text(&mut s, [60.0, R + 120.0], "9'-0\" A.F.F.");
    text(&mut s, [300.0, R + 120.0], "CLG 8'-0\" GYP");
    layer(&mut s, "A-CLNG-SOFT");
    rect(&mut s, [400.0, R + 6.0], [474.0, R + 234.0]);
    s.execute("hatch", &json!({"points": [[430, R + 100.0]], "pattern": "ANSI31"})).unwrap();
    text(&mut s, [410.0, R + 150.0], "SOFFIT 7'-0\"");
    layer(&mut s, "E-LITE");
    block(&mut s, "2X4 LT", 24.0, 48.0, [100.0, R + 100.0]);
    layer(&mut s, "M-HVAC");
    block(&mut s, "SD-1", 12.0, 12.0, [180.0, R + 190.0]);
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000], "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "role": "wall"}, {"layer": "A-AREA-IDEN", "role": "room_tag"}, {"layer": "E-LITE", "role": "fixture"}],
            "rooms": rooms
        }}),
    )
    .unwrap();
    s
}

const REGION: [f64; 4] = [-100.0, R - 100.0, 1000.0, R + 500.0];

/// Rooms the spec knows by number alone each take their own area's height (Q6426: every such
/// room's name is blank, and the first of them took both).
#[test]
fn rooms_known_by_number_take_their_own_rcp_heights() {
    let mut s = drawing_tagged(["101", "102"], json!([{"name": "", "number": "101"}, {"name": "", "number": "102"}]));
    s.execute("rcp.read", &json!({"region": REGION, "level": "L1", "apply": true})).unwrap();
    let sp = s.execute("bspec.get", &json!({})).unwrap();
    let rooms = sp["spec"]["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 2, "{rooms:?}");
    let room = |n: &str| rooms.iter().find(|r| r["number"] == n).unwrap()["ceiling_ft"].clone();
    assert_eq!((room("101"), room("102")), (json!(9.0), json!(8.0)), "{rooms:?}");
}

#[test]
fn the_rcp_gives_heights_grids_soffits_and_fixtures() {
    let mut s = drawing();
    let r = s.execute("rcp.read", &json!({"region": REGION, "level": "L1"})).unwrap();
    assert_eq!(r["offset"], json!([0.0, -R]), "lined up on the walls");
    let ceilings = r["ceilings"].as_array().unwrap();
    assert_eq!(ceilings.len(), 2, "{r}");
    let office = ceilings.iter().find(|c| c["height_ft"] == json!(9.0)).unwrap();
    assert_eq!(office["grid"]["spacing_in"], json!([24.0, 48.0]), "2×4 tiles: {office}");
    let corridor = ceilings.iter().find(|c| c["height_ft"] == json!(8.0)).unwrap();
    assert!(corridor.get("grid").is_none(), "gypsum: {corridor}");
    // The office's area is the room's, on the floor plan.
    let xs: Vec<f64> = office["outline"].as_array().unwrap().iter().map(|p| p[0].as_f64().unwrap()).collect();
    let ys: Vec<f64> = office["outline"].as_array().unwrap().iter().map(|p| p[1].as_f64().unwrap()).collect();
    assert_eq!((xs.iter().cloned().fold(f64::INFINITY, f64::min), xs.iter().cloned().fold(0.0, f64::max)), (6.0, 234.0));
    assert_eq!((ys.iter().cloned().fold(f64::INFINITY, f64::min), ys.iter().cloned().fold(0.0, f64::max)), (6.0, 234.0));
    // The soffit at its note's height.
    assert_eq!(r["soffits"].as_array().unwrap().len(), 1);
    assert_eq!(r["soffits"][0]["height_ft"], json!(7.0));
    // The light and the diffuser, centred in their tiles (the grid crosses at x 216 and y 54 on
    // the plan; tiles 24" along x, 48" along y).
    let items = r["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{r}");
    let light = items.iter().find(|i| i["kind"] == "fixture").unwrap();
    assert_eq!((light["at"].clone(), light["size_in"].clone()), (json!([108.0, 78.0]), json!([24.0, 48.0])), "{light}");
    let diff = items.iter().find(|i| i["kind"] == "diffuser").unwrap();
    assert_eq!(diff["at"], json!([180.0, 174.0]), "{diff}");
    // Applied: the spec has them and the rooms take their heights.
    s.execute("rcp.read", &json!({"region": REGION, "level": "L1", "apply": true})).unwrap();
    let sp = s.execute("bspec.get", &json!({})).unwrap();
    assert_eq!(sp["spec"]["rcp"]["ceilings"].as_array().unwrap().len(), 2);
    let room = |n: &str| sp["spec"]["rooms"].as_array().unwrap().iter().find(|r| r["name"] == n).unwrap()["ceiling_ft"].clone();
    assert_eq!((room("Office"), room("Corridor")), (json!(9.0), json!(8.0)));
    let parts: Vec<String> =
        sp["parts"].as_array().unwrap().iter().filter(|p| p["section"] == "rcp").map(|p| p["text"].as_str().unwrap().to_string()).collect();
    assert!(parts.iter().any(|t| t == "Ceiling 1 (Office) on L1: 24×48\" grid at 9'-0\""), "{parts:?}");
    assert!(parts.iter().any(|t| t == "In the ceilings: 1 light fixtures, 1 diffusers"), "{parts:?}");
    // Errors.
    assert!(s.execute("rcp.read", &json!({"region": REGION})).is_err());
    assert!(s.execute("rcp.read", &json!({"region": REGION, "level": "L9"})).is_err());
    assert!(s.execute("rcp.read", &json!({"region": REGION, "level": "L1", "offset": [1]})).is_err());
}

fn made(s: &Session, part: &str) -> Vec<Mesh> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some(part))
        .filter_map(|e| if let EntityKind::Mesh(m) = &e.kind { Some(m.clone()) } else { None })
        .collect()
}

fn z(m: &Mesh) -> (f64, f64) {
    m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v.z), hi.max(v.z)))
}

#[test]
fn model_build_hangs_the_ceilings() {
    let mut s = drawing();
    s.execute("rcp.read", &json!({"region": REGION, "level": "L1", "apply": true})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert_eq!([&r["rcpCeilings"], &r["grids"], &r["soffits"], &r["lights"], &r["diffusers"]].map(|v| v.as_u64().unwrap()), [2, 1, 1, 1, 1], "{r}");
    assert_eq!(r["ceilings"], json!(2), "the RCP's ceilings replace the rooms': {r}");
    let mut heights: Vec<f64> = made(&s, "ceiling").iter().map(|m| z(m).0).collect();
    heights.sort_by(f64::total_cmp);
    assert_eq!(heights, vec![96.0, 108.0]);
    // The grid's tees hang 1½" under the 9' ceiling; 9 lines one way, 4 the other.
    let grid = &made(&s, "grid")[0];
    assert_eq!(z(grid), (106.5, 108.0));
    assert_eq!(grid.faces.len(), 6 * (9 + 4), "{}", grid.faces.len());
    // The light 4" deep under the ceiling over its tile; the soffit from 7' up to the ceiling.
    let light = &made(&s, "light")[0];
    assert_eq!(z(light), (104.0, 108.0));
    let x = light.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v.x), hi.max(v.x)));
    assert_eq!(x, (96.0, 120.0));
    assert_eq!(z(&made(&s, "soffit")[0]), (84.0, 108.0));
}

/// The plan area of a built ceiling mesh: its lowest faces (sq in).
fn plan_area(m: &Mesh) -> f64 {
    let lo = z(m).0;
    m.faces
        .iter()
        .filter_map(|f| {
            let p: Vec<_> = f.v.iter().filter_map(|i| m.vertices.get(*i as usize)).collect();
            (p.len() >= 3 && p.iter().all(|v| (v.z - lo).abs() < 1e-6)).then(|| {
                let n = p.len();
                (0..n).map(|i| p[i].x * p[(i + 1) % n].y - p[(i + 1) % n].x * p[i].y).sum::<f64>().abs() / 2.0
            })
        })
        .sum()
}

/// Q6784: a ceiling zone the plan draws inside an area its walls close is its own ceiling. The
/// corridor's plan draws a 2x2 grid up to a line 6'-6" short of its end and a gypsum ceiling
/// beyond it, each with its height tag: two ceilings, the gypsum zone at its own height in the
/// corridor's room, the lay-in ceiling built less the gypsum zone.
#[test]
fn a_zone_drawn_inside_a_walled_area_is_its_own_ceiling() {
    let mut s = Session::new();
    walls(&mut s, 0.0);
    layer(&mut s, "A-AREA-IDEN");
    text(&mut s, [100.0, 120.0], "OFFICE");
    text(&mut s, [340.0, 120.0], "CORRIDOR");
    walls(&mut s, R);
    layer(&mut s, "A-CLNG-GRID");
    for i in 0..6 {
        let x = 256.0 + 24.0 * f64::from(i);
        line(&mut s, [x, R + 6.0], [x, R + 234.0]);
    }
    for j in 0..9 {
        let y = R + 18.0 + 24.0 * f64::from(j);
        line(&mut s, [246.0, y], [400.0, y]);
    }
    // Where the lay-in ceiling stops and the gypsum starts.
    line(&mut s, [400.0, R + 6.0], [400.0, R + 234.0]);
    layer(&mut s, "A-CLNG-NOTE");
    text(&mut s, [60.0, R + 120.0], "9'-0\" A.F.F.");
    text(&mut s, [292.0, R + 128.0], "8'-0\" A.F.F.");
    text(&mut s, [420.0, R + 120.0], "CLG 9'-6\" GYP");
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000], "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "role": "wall"}, {"layer": "A-AREA-IDEN", "role": "room_tag"}],
            "rooms": [{"name": "Office"}, {"name": "Corridor"}]
        }}),
    )
    .unwrap();
    let r = s.execute("rcp.read", &json!({"region": REGION, "level": "L1", "apply": true})).unwrap();
    let ceilings = r["ceilings"].as_array().unwrap();
    assert_eq!(ceilings.len(), 3, "the office, the corridor's lay-in and its gypsum zone: {r}");
    let at = |h: f64| ceilings.iter().find(|c| c["height_ft"] == json!(h)).unwrap_or_else(|| panic!("a ceiling at {h}: {r}"));
    let xs = |c: &serde_json::Value| {
        let v: Vec<f64> = c["outline"].as_array().unwrap().iter().map(|p| p[0].as_f64().unwrap()).collect();
        (v.iter().cloned().fold(f64::INFINITY, f64::min), v.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
    };
    let (lay_in, gyp) = (at(8.0), at(9.5));
    assert_eq!(xs(lay_in), (246.0, 474.0), "the area the walls close: {lay_in}");
    assert!(lay_in["grid"]["spacing_in"] == json!([24.0, 24.0]), "2x2: {lay_in}");
    assert_eq!(xs(gyp), (400.0, 474.0), "the gypsum zone the plan's line closes: {gyp}");
    assert_eq!(gyp["room"], lay_in["room"], "in the corridor's room: {gyp}");
    // Built: the lay-in ceiling less the gypsum zone, the zone at its own height.
    let b = s.execute("model.build", &json!({})).unwrap();
    // Each ceiling's face is its own board's (Q6806): a sheet bought for one ceiling whose offcuts
    // hang on its neighbours (the office's on the lay-in, the lay-in's on the zone) moves none.
    let fin = &b["ceilingFinish"];
    assert_eq!(fin["ceilingsMoved"], json!(0), "no ceiling taken to another's boards: {fin}");
    let built = made(&s, "ceiling");
    let of_height = |h: f64| built.iter().filter(|m| (z(m).0 - h).abs() < 1e-6).map(plan_area).sum::<f64>();
    assert!((of_height(108.0) - 228.0 * 228.0).abs() < 1.0, "the office at its 9'-0\" tag: {}", of_height(108.0));
    assert!((of_height(96.0) - (400.0 - 246.0) * 228.0).abs() < 1.0, "the lay-in ceiling less the zone: {}", of_height(96.0));
    assert!((of_height(114.0) - (474.0 - 400.0) * 228.0).abs() < 1.0, "the gypsum zone: {}", of_height(114.0));
}

/// Three rooms side by side between 12" full-height partitions (101, 102, 103 west to east, each
/// 228" × 228" inside), the RCP drawn above with its outside walls only, and the level's spec.
fn three_rooms(rcp_tag: Option<&str>) -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [720.0, 240.0]);
    for x in [6.0, 246.0, 486.0] {
        rect(&mut s, [x, 6.0], [x + 228.0, 234.0]);
    }
    layer(&mut s, "A-AREA-IDEN");
    for (x, n) in [(120.0, "101"), (360.0, "102"), (600.0, "103")] {
        text(&mut s, [x, 120.0], n);
    }
    if let Some(tag) = rcp_tag {
        layer(&mut s, "A-WALL");
        rect(&mut s, [0.0, R], [720.0, R + 240.0]);
        rect(&mut s, [6.0, R + 6.0], [714.0, R + 234.0]);
        layer(&mut s, "A-CLNG-NOTE");
        text(&mut s, [300.0, R + 120.0], tag);
    }
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000], "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "role": "wall"}, {"layer": "A-AREA-IDEN", "role": "room_tag"}],
            "rooms": [{"name": "", "number": "101"}, {"name": "", "number": "102"}, {"name": "", "number": "103"}]
        }}),
    )
    .unwrap();
    s
}

/// Each built ceiling: its plan x extent, its height (z) and its room tag, west to east.
fn ceilings_built(s: &Session) -> Vec<((f64, f64), f64, String)> {
    let mut v: Vec<((f64, f64), f64, String)> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("ceiling"))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let x = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v.x), hi.max(v.x)));
            let room = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("room:")).unwrap_or_default().to_string();
            Some(((x.0.round(), x.1.round()), (z(m).0 * 100.0).round() / 100.0, room))
        })
        .collect();
    v.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
    v
}

/// One RCP height area over three rooms (its partitions not drawn on the RCP's wall layer): the
/// area gives every room in it its height, and each room is its own ceiling, bounded by its own
/// wall faces at that height, none across a partition (Q6805).
#[test]
fn an_rcp_area_over_three_rooms_is_a_ceiling_per_room() {
    let mut s = three_rooms(Some("GYP. BD. 7'-10\" A.F.F."));
    let read = s.execute("rcp.read", &json!({"region": REGION, "level": "L1", "apply": true})).unwrap();
    assert_eq!(read["ceilings"].as_array().unwrap().len(), 1, "one area on the RCP: {read}");
    let r = s.execute("model.build", &json!({})).unwrap();
    let got = ceilings_built(&s);
    assert_eq!(
        got,
        vec![((6.0, 234.0), 94.0, "101".to_string()), ((246.0, 474.0), 94.0, "102".to_string()), ((486.0, 714.0), 94.0, "103".to_string())],
        "a ceiling per room at 7'-10\""
    );
    assert_eq!((&r["rcpCeilings"], &r["replacedCeilings"]), (&json!(3), &json!(3)));
    let sp = s.execute("bspec.get", &json!({})).unwrap();
    let heights: Vec<serde_json::Value> = sp["spec"]["rooms"].as_array().unwrap().iter().map(|r| r["ceiling_ft"].clone()).collect();
    let h = json!(94.0 / 12.0);
    assert_eq!(heights, vec![h.clone(), h.clone(), h], "every room in the area takes its height");
}

/// An area set in the spec over 101, 102 and the west half of 103: 101 and 102 at its height, 103
/// in two (its west part at the area's height, the rest at the room's own), never across the
/// partitions; a room no area covers keeps its own ceiling.
#[test]
fn an_area_splits_at_the_rooms_it_covers_and_leaves_the_rest_of_a_room_its_own() {
    let mut s = three_rooms(None);
    let mut sp = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    sp["rcp"] = json!({"ceilings": [{"level": "L1", "outline": [[6, 6], [600, 6], [600, 234], [6, 234]], "height_ft": 7.5}]});
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let got = ceilings_built(&s);
    assert_eq!(
        got,
        vec![
            ((6.0, 234.0), 90.0, "101".to_string()),
            ((246.0, 474.0), 90.0, "102".to_string()),
            ((486.0, 600.0), 90.0, "103".to_string()),
            ((600.0, 714.0), 108.0, "103".to_string())
        ]
    );
    // Without the area: the three rooms' own ceilings at the level's 9'.
    sp["rcp"] = json!({"ceilings": [{"level": "L1", "outline": [[6, 6], [234, 6], [234, 234], [6, 234]], "height_ft": 8.0}]});
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let got = ceilings_built(&s);
    let zs: Vec<f64> = got.iter().map(|c| c.1).collect();
    assert_eq!(zs, vec![96.0, 108.0, 108.0], "the rooms the area misses keep theirs: {got:?}");
}
