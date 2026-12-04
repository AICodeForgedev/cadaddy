//! Q6962 fix-wall-device-face-behind-finish: a wall device's box is flush with the board of the
//! face it serves and its plate is on the finished surface, its face proud of the outermost
//! finish laid on that face (the paint coats), never covered by it. A made-up one-storey
//! building: typed exterior walls and a partition (studs, gypsum board each side), painted rooms,
//! a receptacle and a data outlet on the partition, a switch on an exterior wall.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::props::{self, Props};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle};
use serde_json::{Value, json};

const T: f64 = 7.25;
const HALF: f64 = 4.875 / 2.0;
/// The plate's depth the rule data gives (inches).
const PLATE_IN: f64 = 0.125;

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

fn text(s: &mut Session, at: [f64; 2], value: &str) {
    s.execute("text", &json!({"at": at, "text": value, "height": 6.0})).unwrap();
}

fn layers(side1: Value, core: Value, side2: Value) -> Value {
    let mut v: Vec<Value> = Vec::new();
    for (side, list) in [("side1", side1), ("core", core), ("side2", side2)] {
        for l in list.as_array().cloned().unwrap_or_default() {
            let mut l = l;
            l["side"] = json!(side);
            v.push(l);
        }
    }
    json!(v)
}

/// The building, built with its trades' pieces (`paint_coats`: the rooms' paint system).
fn building(paint_coats: u32) -> (Session, Value) {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [480.0, 288.0]);
    rect(&mut s, [T, T], [480.0 - T, 288.0 - T]);
    for dx in [-HALF, HALF] {
        line(&mut s, [240.0 + dx, T], [240.0 + dx, 288.0 - T]);
    }
    layer(&mut s, "A-ROOM-NAME");
    text(&mut s, [120.0, 144.0], "901");
    text(&mut s, [360.0, 144.0], "902");
    let board = |t: f64| json!([{"material": "5/8\" gypsum board", "thickness_in": t, "category": "board"}]);
    let exterior = json!({
        "tag": "X1", "description": "EXTERIOR WALL", "external": true, "source": "sample legend, mark X1",
        "layers": layers(
            json!([{"material": "1/2\" wood structural panel sheathing", "thickness_in": 0.5, "category": "sheathing"}]),
            json!([{"material": "2x6 wood studs @ 24\" o.c.", "thickness_in": 5.5, "category": "framing"}]),
            json!([{"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board"}]))
    });
    let partition = json!({
        "tag": "P1", "description": "PARTITION", "source": "sample legend, mark P1",
        "layers": layers(board(0.625),
            json!([{"material": "3 5/8\" metal studs", "thickness_in": 3.625, "category": "framing", "spacing_in": 16.0}]),
            board(0.625))
    });
    let device = |id: &str, kind: &str, at: [f64; 2]| {
        json!({"id": format!("device:1:{id}"), "kind": kind, "level": "1", "at_ft": at, "fields": {
            "symbol": {"value": id, "source": "plan"}, "sheet": {"value": "Sample E1", "source": "plan"},
            "circuit": {"value": "LPX-3", "source": "plan"}
        }})
    };
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [
            {"name": "X1", "thickness_in": 7.25, "from": "pairs", "assembly": exterior},
            {"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": partition}
        ],
        "walls": [{"level": "1", "a": [240.0, T], "b": [240.0, 288.0 - T], "wall_type": "P1"}],
        "trades": {"rules": {"finishes.paint_coats": paint_coats}},
        "rooms": [
            {"name": "OFFICE", "number": "901", "level": "1"},
            {"name": "OFFICE", "number": "902", "level": "1"}
        ],
        // A receptacle and a data outlet drawn just off the partition's room-901 face, a switch
        // just off the exterior wall's inside face.
        "tags": [
            device("R1", "receptacle", [19.6, 8.0]),
            device("D1", "data_outlet", [19.6, 14.0]),
            device("S1", "switch", [10.0, 0.9]),
        ],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let b = s.execute("model.build", &json!({})).unwrap();
    (s, b)
}

fn ps(e: &Entity) -> Props {
    props::read(&e.common.xdata)
}

fn get(p: &Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

fn part(e: &Entity) -> String {
    e.common.xdata.iter().find_map(|t| t.value.strip_prefix("part:atom:").map(str::to_string)).unwrap_or_default()
}

fn verts(e: &Entity) -> Vec<[f64; 3]> {
    match &e.kind {
        EntityKind::Mesh(m) => m.vertices.iter().map(|v| [v.x, v.y, v.z]).collect(),
        _ => Vec::new(),
    }
}

/// One wall device as the check measures it: along its face's direction from its middle, its
/// face, the outermost finish and board laid over its face on its wall, its box's front.
#[derive(Debug)]
struct Measured {
    kind: String,
    face: f64,
    finish: Option<f64>,
    board: Option<f64>,
    box_front: Option<f64>,
}

/// Every wall device of the model, measured (the check of the finding: face − outermost finish
/// ≥ 0, the box's front within 1/8" of the board's face).
fn measure(d: &Drawing) -> Vec<Measured> {
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| made_as(e).as_deref() == Some("device")) {
        let p = ps(e);
        let Some(host) = Handle::parse_hex(get(&p, "host_wall").trim()) else { continue };
        let Some((nx, ny)) =
            get(&p, "face_normal").split_once(',').and_then(|(x, y)| Some((x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?)))
        else {
            continue;
        };
        let vs = verts(e);
        let n = vs.len() as f64;
        let (cx, cy) = (vs.iter().map(|v| v[0]).sum::<f64>() / n, vs.iter().map(|v| v[1]).sum::<f64>() / n);
        let (zlo, zhi) = vs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v[2]), b.max(v[2])));
        let along = |v: &[f64; 3]| (v[0] - cx) * -ny + (v[1] - cy) * nx;
        // Along the face's direction, absolute (comparable between builds).
        let out_of = |v: &[f64; 3]| v[0] * nx + v[1] * ny;
        let (alo, ahi) = vs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(along(v)), b.max(along(v))));
        let face = vs.iter().map(out_of).fold(f64::NEG_INFINITY, f64::max);
        // The outermost block of the host's pieces of `kind` over the device, on its side.
        let outer = |kind: &str| -> Option<f64> {
            d.model
                .iter()
                .filter(|x| part(x) == kind && get(&ps(x), "host") == host.hex())
                .flat_map(|x| verts(x).chunks(8).map(<[[f64; 3]]>::to_vec).collect::<Vec<_>>())
                .filter(|c| {
                    let (a0, a1) = c.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(along(v)), b.max(along(v))));
                    let (z0, z1) = c.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v[2]), b.max(v[2])));
                    let mid = c.iter().map(out_of).sum::<f64>() / c.len() as f64;
                    a0 < ahi - 0.01 && a1 > alo + 0.01 && z0 < zhi - 0.01 && z1 > zlo + 0.01 && mid > face - 3.0
                })
                .flat_map(|c| c.iter().map(out_of).collect::<Vec<_>>())
                .reduce(f64::max)
        };
        let box_front = Handle::parse_hex(get(&p, "box").trim())
            .and_then(|b| d.model.get(b))
            .map(|b| verts(b).iter().map(out_of).fold(f64::NEG_INFINITY, f64::max));
        out.push(Measured { kind: get(&p, "kind"), face, finish: outer("paint"), board: outer("sheet"), box_front });
    }
    out
}

/// The rule, on every wall device of `d`.
fn assert_on_finish(d: &Drawing, why: &str) -> Vec<Measured> {
    let m = measure(d);
    assert_eq!(m.len(), 3, "{why}: three wall devices: {m:#?}");
    for x in &m {
        let (Some(finish), Some(board)) = (x.finish, x.board) else { panic!("{why}: paint and board over {x:?}") };
        assert!(finish > board, "{why}: the paint over the board: {x:?}");
        let proud = x.face - finish;
        assert!(proud >= 0.0, "{why}: the {} face {proud:.3}\" behind the paint: {x:?}", x.kind);
        assert!((proud - PLATE_IN).abs() < 1.0 / 32.0, "{why}: the {} face proud by the plate's depth, not {proud:.3}\": {x:?}", x.kind);
        if let Some(bf) = x.box_front {
            assert!((bf - board).abs() <= 0.125 + 1e-9, "{why}: the {} box's front {:.3}\" off the board's face: {x:?}", x.kind, bf - board);
        }
    }
    assert!(m.iter().any(|x| x.box_front.is_some()), "{why}: a device's box: {m:#?}");
    m
}

#[test]
fn wall_devices_stand_proud_of_the_paint_their_boxes_on_the_board() {
    let (s, b) = building(3);
    let d = s.doc().unwrap();
    let r = &b["wallDeviceFinish"];
    assert!(r["devicesOnFinish"].as_u64().unwrap_or(0) >= 3, "{r}");
    assert_on_finish(d, "after the build");
    // Each moved device keeps where it was built beside where it is, with the rule.
    for e in d.model.iter().filter(|e| made_as(e).as_deref() == Some("device")) {
        let p = ps(e);
        assert!(p.get("design:location").is_some(), "{p:?}");
        assert!(p.get("location").and_then(|l| l.source.doc.clone()).is_some_and(|t| t.contains("Q6962")), "{p:?}");
        assert!(get(&p, "face_on_finish").contains("proud"), "{p:?}");
    }
}

#[test]
fn laying_the_pieces_again_leaves_the_devices_where_they_are() {
    let (mut s, _) = building(2);
    let first = measure(s.doc().unwrap());
    let r = s.execute("bim.atoms.build", &json!({})).unwrap();
    assert_eq!(r["wall_device_finish"]["devicesOnFinish"].as_u64(), Some(0), "{}", r["wall_device_finish"]);
    let again = assert_on_finish(s.doc().unwrap(), "after bim.atoms.build again");
    for (a, b) in first.iter().zip(&again) {
        assert!((a.face - b.face).abs() < 1e-6, "moved again: {a:?} {b:?}");
    }
}

#[test]
fn more_coats_bring_the_devices_further_forward() {
    let thin = measure(building(1).0.doc().unwrap());
    let thick = measure(building(4).0.doc().unwrap());
    for (a, b) in thin.iter().zip(&thick) {
        assert!(b.face > a.face + 0.05, "the face follows the finish: {a:?} {b:?}");
    }
}
