//! Q6818 fix-wallgen-heavy-pair-regression: choosing between the readings of a wall by their
//! pens (Q6764) must never take another wall's place. A heavy wall stands 1" from a longer,
//! lighter partition; a heavy face of the first paired with the far face of the second is a
//! reading heavier than the partition's own, and taken first it moved the partition onto the
//! gap and dropped the rest of it (with the receptacles on it). The partition stays between its
//! own faces, the wall teed onto it stays, a heavy wall with thin layer lines inside is still
//! built to its heavy outline, and each receptacle stays on the face of the room it is drawn in.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Entity, EntityKind};
use serde_json::{Value, json};

/// The building, inches: 50' × 24', its outside wall 6" (heavy).
const W: f64 = 600.0;
const H: f64 = 288.0;
const T: f64 = 6.0;
/// The heavy wall: faces at these x, from the south wall's inside face up to `HEAVY_TOP`.
const HEAVY: (f64, f64) = (293.0, 299.0);
const HEAVY_TOP: f64 = 144.0;
/// The lighter partition 1" east of it, the building's full depth.
const PART: (f64, f64) = (300.0, 304.875);
/// The partition teed onto the partition's east face, running east to the outside wall.
const TEE: (f64, f64) = (200.0, 204.875);
/// A heavy wall drawn with thin layer lines inside (a channel and a stud's face).
const LAYERED: (f64, f64) = (120.0, 127.25);
const LAYER_LINES: [f64; 2] = [120.625, 126.125];
/// Receptacles drawn on the partition's east face (y, inches): beside the heavy wall and past it.
const RECEPTACLES: [f64; 2] = [96.0, 240.0];

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn pen(s: &mut Session, mm: f64) {
    s.execute("lweight", &json!({"lineweight": mm})).unwrap();
}

/// The plan: outlines in a heavy pen (0.50 mm), the partitions in a lighter one (0.35 mm), the
/// layer lines thin (0.18 mm).
fn plan(s: &mut Session) {
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    pen(s, 0.5);
    for i in [0.0, T] {
        line(s, [i, i], [W - i, i]);
        line(s, [W - i, i], [W - i, H - i]);
        line(s, [W - i, H - i], [i, H - i]);
        line(s, [i, H - i], [i, i]);
    }
    for x in [HEAVY.0, HEAVY.1] {
        line(s, [x, T], [x, HEAVY_TOP]);
    }
    for x in [LAYERED.0, LAYERED.1] {
        line(s, [x, T], [x, H - T]);
    }
    pen(s, 0.35);
    for x in [PART.0, PART.1] {
        line(s, [x, T], [x, H - T]);
    }
    for y in [TEE.0, TEE.1] {
        line(s, [PART.1, y], [W - T, y]);
    }
    pen(s, 0.18);
    for x in LAYER_LINES {
        line(s, [x, T], [x, H - T]);
    }
}

fn build() -> (Session, Value) {
    let mut s = Session::new();
    plan(&mut s);
    let tags: Vec<Value> = RECEPTACLES
        .iter()
        .map(|y| {
            let at = [(PART.1 + 1.0) / 12.0, y / 12.0];
            json!({"id": format!("device:1:{},{}", at[0], at[1]), "kind": "receptacle", "level": "1", "at_ft": at, "fields": {
                "symbol": {"value": "R1", "source": "plan"}, "sheet": {"value": "E-1", "source": "plan"},
                "circuit": {"value": "A-1", "source": "plan"}, "mount_height_in": {"value": "18", "source": "note"}
            }})
        })
        .collect();
    let spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 800, 500]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X"}],
        "wall_types": [{"name": "X", "thickness_in": 6}],
        "tags": tags
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    (s, r)
}

/// A mesh entity's extent in plan: (x lo, x hi, y lo, y hi).
fn extent(e: &Entity) -> Option<(f64, f64, f64, f64)> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for v in &m.vertices {
        x0 = x0.min(v.x);
        x1 = x1.max(v.x);
        y0 = y0.min(v.y);
        y1 = y1.max(v.y);
    }
    (x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()).then_some((x0, x1, y0, y1))
}

fn walls(s: &Session) -> Vec<(f64, f64, f64, f64)> {
    let d = s.doc().unwrap();
    let mut out: Vec<(f64, f64, f64, f64)> = d.model.iter().filter(|e| made_as(e).as_deref() == Some("wall")).filter_map(|e| extent(e)).collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.total_cmp(&b.2)).then(a.1.total_cmp(&b.1)).then(a.3.total_cmp(&b.3)));
    out
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.25
}

/// How much of the building's depth walls between `faces` (x, each within ¼") cover, inches.
fn run_between(ws: &[(f64, f64, f64, f64)], faces: (f64, f64)) -> f64 {
    ws.iter().filter(|w| near(w.0, faces.0) && near(w.1, faces.1)).map(|w| w.3 - w.2).sum()
}

#[test]
fn a_heavy_wall_beside_a_lighter_partition_never_takes_its_place() {
    let (s, r) = build();
    let ws = walls(&s);
    let notes = &r["notes"];
    // The partition between its own faces the building's full depth (the pair across the gap
    // took its place along the heavy wall and the rest of it was dropped).
    let part = run_between(&ws, PART);
    assert!(part >= (H - 2.0 * T) - 12.0, "the partition between its faces along {part:.1}\" of {}\": {ws:?} {notes}", H - 2.0 * T);
    assert!(!ws.iter().any(|w| w.0 < PART.0 - 0.25 && w.1 > PART.0 + 0.25 && w.0 > HEAVY.0 + 0.25), "a wall across the gap: {ws:?} {notes}");
    // The heavy wall as drawn.
    assert!(run_between(&ws, HEAVY) >= HEAVY_TOP - T - 12.0, "the heavy wall: {ws:?} {notes}");
    // The wall teed onto the partition stays, between its faces.
    assert!(ws.iter().any(|w| near(w.2, TEE.0) && near(w.3, TEE.1) && w.1 > W - T - 12.0), "the tee wall: {ws:?} {notes}");
    // The heavy wall with layer lines inside: built to its heavy outline (Q6764).
    assert!(run_between(&ws, LAYERED) >= (H - 2.0 * T) - 12.0, "the layered wall to its heavy lines: {ws:?} {notes}");
    // Each receptacle on the partition's east face, in the room it is drawn in.
    let d = s.doc().unwrap();
    let devices: Vec<(f64, f64, f64, f64)> = d.model.iter().filter(|e| made_as(e).as_deref() == Some("device")).filter_map(|e| extent(e)).collect();
    assert_eq!(devices.len(), RECEPTACLES.len(), "{devices:?} {notes}");
    for y in RECEPTACLES {
        let on = devices.iter().find(|e| (e.2 + e.3) / 2.0 > y - 12.0 && (e.2 + e.3) / 2.0 < y + 12.0);
        let Some(e) = on else { panic!("no receptacle near y {y}: {devices:?}") };
        // Set in the partition at its east face (its body from that face in), never at the
        // west face nor out in the room.
        let mid = (e.0 + e.1) / 2.0;
        assert!(
            mid > (PART.0 + PART.1) / 2.0 && near(e.1, PART.1) && e.0 >= PART.0 - 0.25,
            "the receptacle drawn at y {y} on the partition's east face ({}): {e:?} {ws:?}",
            PART.1
        );
    }
}
