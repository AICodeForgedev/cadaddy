//! One ceiling plane, one sheet layout (fix-fix-ceiling-sheet-fragments-counted). A made-up room
//! 12' x 25' inside, a bath partition across it that stops at the ceiling, and a rated ceiling of
//! two layers of 5/8" Type X board over both parts: each layer is one grid of 4' x 12' sheets
//! over the whole ceiling (the partition under it doesn't cut it), a sheet cut by the outline is
//! one sheet (its body the part kept), and no two sheets of a layer lie over each other. A wall
//! that runs past the ceiling does cut it, and an area the reflected ceiling plan draws twice is
//! boarded once.

use std::collections::BTreeMap;

use cadaddy_doc::props;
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

fn text(s: &mut Session, at: [f64; 2], value: &str) {
    s.execute("text", &json!({"at": at, "text": value, "height": 6.0})).unwrap();
}

/// The shell's thickness and the partition's (inches).
const T: f64 = 7.25;
const P: f64 = 4.875;
/// The room inside: 25' x 12'.
const W: f64 = 300.0;
const D: f64 = 144.0;
/// The partition's centreline, 5' in from the west face.
const PX: f64 = T + 60.0;

/// The rated ceiling type: two layers of 5/8" Type X board.
fn ceiling_type() -> Value {
    let board = json!({"material": "5/8\" Type X gypsum board", "thickness_in": 0.625, "category": "board"});
    json!({"name": "C1", "kind": "gypsum", "fire_rating": "1 HR", "layers": [board, board]})
}

/// The made-up room. `partition_ft`: the partition's height (9: it stops at the 9' ceiling; none:
/// floor to floor, past the ceiling). `rcp`: reflected ceiling plan areas (sheet units).
fn room(partition_ft: Option<f64>, rcp: Option<Value>) -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [W + 2.0 * T, D + 2.0 * T]);
    rect(&mut s, [T, T], [T + W, T + D]);
    layer(&mut s, "A-WALL-PART");
    for dx in [-P / 2.0, P / 2.0] {
        line(&mut s, [PX + dx, T], [PX + dx, T + D]);
    }
    layer(&mut s, "A-ROOM-NAME");
    text(&mut s, [T + 30.0, T + 72.0], "102");
    text(&mut s, [T + 180.0, T + 72.0], "101");
    let mut partition = json!({"name": "P1", "thickness_in": P});
    if let Some(h) = partition_ft {
        partition["height_ft"] = json!(h);
    }
    let mut spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]}],
        "layers": [{"layer": "A-WALL", "role": "wall"}, {"layer": "A-WALL-PART", "role": "wall", "wall_type": "P1"}],
        "wall_types": [partition],
        "ceiling_types": [ceiling_type()],
        "rooms": [
            {"name": "SLEEPING", "number": "101", "level": "1", "ceiling_type": "C1"},
            {"name": "BATH", "number": "102", "level": "1", "ceiling_type": "C1"}
        ]
    });
    if let Some(r) = rcp {
        spec["rcp"] = r;
    }
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert!(r["tradePieces"].as_u64().unwrap_or(0) > 0, "the build lays out trade pieces: {r}");
    s
}

/// One ceiling sheet: its layer, its area (sq ft) and the plan boxes of the parts it is (sheet
/// units: its body's undersides).
struct Sheet {
    layer: String,
    area: f64,
    parts: Vec<([f64; 2], [f64; 2])>,
}

/// The ceiling board sheets the model holds.
fn sheets(s: &Session) -> Vec<Sheet> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("atom"))
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:sheet"))
        .filter_map(|e| {
            let ps = props::read(&e.common.xdata);
            if ps.get("face").map(|p| p.text().to_string()).as_deref() != Some("ceiling") {
                return None;
            }
            let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let z = m.vertices.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
            let parts = m
                .faces
                .iter()
                .filter_map(|f| {
                    let p: Vec<_> = f.v.iter().filter_map(|i| m.vertices.get(*i as usize)).collect();
                    if p.len() < 3 || p.iter().any(|v| (v.z - z).abs() > 1e-6) {
                        return None;
                    }
                    let lo = [p.iter().map(|v| v.x).fold(f64::INFINITY, f64::min), p.iter().map(|v| v.y).fold(f64::INFINITY, f64::min)];
                    let hi = [p.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max), p.iter().map(|v| v.y).fold(f64::NEG_INFINITY, f64::max)];
                    Some((lo, hi))
                })
                .collect();
            Some(Sheet {
                layer: ps.get("layer").map(|p| p.text().to_string()).unwrap_or_default(),
                area: ps.get("area_sf").and_then(|p| p.text().parse::<f64>().ok()).unwrap_or(0.0),
                parts,
            })
        })
        .collect()
}

/// The sheets by layer.
fn by_layer(all: &[Sheet]) -> BTreeMap<String, Vec<&Sheet>> {
    let mut out: BTreeMap<String, Vec<&Sheet>> = BTreeMap::new();
    for sh in all {
        out.entry(sh.layer.clone()).or_default().push(sh);
    }
    out
}

/// The pairs of sheets of one layer whose parts lie over each other by more than 1".
fn overlaps(layer: &[&Sheet]) -> Vec<(usize, usize, f64, f64)> {
    let mut out = Vec::new();
    for (i, a) in layer.iter().enumerate() {
        for (j, b) in layer.iter().enumerate().skip(i + 1) {
            for (al, ah) in &a.parts {
                for (bl, bh) in &b.parts {
                    let ox = ah[0].min(bh[0]) - al[0].max(bl[0]);
                    let oy = ah[1].min(bh[1]) - al[1].max(bl[1]);
                    if ox > 1.0 && oy > 1.0 {
                        out.push((i, j, ox, oy));
                    }
                }
            }
        }
    }
    out
}

/// The check the finding gives, per layer: sheets >= area / 48 and <= area / 48 x 1.15, no two
/// over each other by more than 1", and what they cover is the ceiling.
fn check(s: &Session, area_sf: f64, what: &str) {
    let all = sheets(s);
    let layers = by_layer(&all);
    assert_eq!(layers.len(), 2, "{what}: two layers of board: {:?}", layers.keys().collect::<Vec<_>>());
    for (name, layer) in &layers {
        let n = layer.len() as f64;
        let laid: f64 = layer.iter().map(|s| s.area).sum();
        eprintln!("{what}: layer {name}: {n} sheets covering {laid:.2} sq ft of {area_sf:.2} (area / 48 = {:.2})", area_sf / 48.0);
        assert!((laid - area_sf).abs() < 0.01 * area_sf, "{what}: layer {name}'s sheets cover {laid} sq ft of {area_sf}");
        assert!(n >= area_sf / 48.0, "{what}: layer {name}: {n} sheets of 48 sq ft for {area_sf} sq ft");
        assert!(n <= area_sf / 48.0 * 1.15, "{what}: layer {name}: {n} sheets of 4x12 for {area_sf} sq ft (at most {:.2})", area_sf / 48.0 * 1.15);
        let over = overlaps(layer);
        assert!(over.is_empty(), "{what}: layer {name}: sheets over each other: {over:?}");
    }
}

/// Whether a sheet runs on over the partition: two of its parts in one row, one ending at the
/// partition's west face and one starting at its east face.
fn spans_partition(sh: &Sheet) -> bool {
    let (w, e) = (PX - P / 2.0, PX + P / 2.0);
    sh.parts.iter().any(|(al, ah)| {
        (ah[0] - w).abs() < 0.01
            && sh.parts.iter().any(|(bl, bh)| (bl[0] - e).abs() < 0.01 && (bl[1] - al[1]).abs() < 0.01 && (bh[1] - ah[1]).abs() < 0.01)
    })
}

/// The room's ceiling: 25' x 12' less the partition (sq ft).
fn ceiling_sf() -> f64 {
    (W - P) * D / 144.0
}

#[test]
fn a_partition_stopping_under_the_ceiling_leaves_one_layout_over_it() {
    let s = room(Some(9.0), None);
    check(&s, ceiling_sf(), "partition to the ceiling");
    // One grid over both rooms: some sheet runs on over the partition (a part ending at its
    // face in one room, the same row's part starting at its other face in the next).
    let across = sheets(&s).iter().any(spans_partition);
    assert!(across, "a sheet spans the partition that stops under the ceiling");
}

#[test]
fn a_wall_past_the_ceiling_cuts_it() {
    let s = room(None, None);
    let all = sheets(&s);
    assert!(!all.is_empty());
    // No sheet runs over the partition that rises past the ceiling: each room is boarded alone.
    assert!(!all.iter().any(spans_partition), "a sheet runs through the full-height wall");
    for (name, layer) in by_layer(&all) {
        assert!(overlaps(&layer).is_empty(), "layer {name}");
        let laid: f64 = layer.iter().map(|s| s.area).sum();
        assert!((laid - ceiling_sf()).abs() < 0.01 * ceiling_sf(), "layer {name}: {laid}");
    }
}

#[test]
fn an_area_the_rcp_draws_twice_is_boarded_once() {
    // The reflected ceiling plan draws the whole room's area and the bath's inside it, both of
    // the one rated ceiling at 9'.
    let (x0, y0, x1, y1) = (T, T, T + W, T + D);
    let whole = json!([[x0, y0], [x1, y0], [x1, y1], [x0, y1]]);
    let bath = json!([[x0, y0], [PX - P / 2.0, y0], [PX - P / 2.0, y1], [x0, y1]]);
    let rcp = json!({"ceilings": [
        {"level": "1", "room": "101", "outline": whole, "height_ft": 9, "ceiling_type": "C1"},
        {"level": "1", "room": "102", "outline": bath, "height_ft": 9, "ceiling_type": "C1"}
    ]});
    let s = room(Some(9.0), Some(rcp));
    // The areas give the rooms their height and type; the ceilings are the rooms' own (Q6805),
    // so the board covers what it covers with no RCP: the rooms, less the partition.
    check(&s, ceiling_sf(), "the bath drawn inside the room's area");
}
