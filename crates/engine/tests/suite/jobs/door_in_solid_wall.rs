//! No door stands in a solid wall (Q6729). Every door cuts every wall its opening crosses (its
//! host and a wall read beside or over it: a rated wall back to back with a partition, a second
//! reading running into the opening), at the schedule's size, a counter shutter only between its
//! sill and head; an open leaf drawn as a thin rectangle is the leaf, never a wall, and never sets
//! which way the door shuts; a scheduled pair is one door of two leaves its full width.
//!
//! The check is the one a person makes walking the model: at 40" above a door's floor (between a
//! counter shutter's sill and head), across its opening, there is no wall.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Arc, Drawing, Entity, EntityKind, Handle, Line, Mesh};
use cadaddy_engine::geom::{Vec2, Vec3};
use serde_json::{Value, json};

/// Feet on the sheet (the drawing is in inches).
fn p(x: f64, y: f64) -> Vec3 {
    Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 }
}

fn push(d: &mut Drawing, layer: &str, kind: EntityKind) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, kind);
    e.common.layer = layer.into();
    d.model.push(e);
}

fn line(d: &mut Drawing, layer: &str, a: (f64, f64), b: (f64, f64)) {
    push(d, layer, EntityKind::Line(Line { a: p(a.0, a.1), b: p(b.0, b.1) }));
}

/// A door swing: a quarter arc about the hinge (feet), radius in inches, counter-clockwise from
/// `from` degrees.
fn swing(d: &mut Drawing, hinge: (f64, f64), r: f64, from: f64) {
    let (start, end) = (from.to_radians(), (from + 90.0).to_radians());
    push(d, "A-DOOR", EntityKind::Arc(Arc { center: p(hinge.0, hinge.1), radius: r, start, end }));
}

/// A rectangle (feet).
fn rect(d: &mut Drawing, layer: &str, x0: f64, y0: f64, x1: f64, y1: f64) {
    line(d, layer, (x0, y0), (x1, y0));
    line(d, layer, (x1, y0), (x1, y1));
    line(d, layer, (x1, y1), (x0, y1));
    line(d, layer, (x0, y1), (x0, y0));
}

/// A 30' x 16' building of 6" outside walls (feet).
fn shell(d: &mut Drawing) {
    rect(d, "A-WALL", 0.0, 0.0, 30.0, 16.0);
    rect(d, "A-WALL", 0.5, 0.5, 29.5, 15.5);
}

/// A 6" partition at x = 15' from the south wall to the north one with a gap from `y0` to `y1`
/// (feet) and its jambs closed, as plans draw a door's opening.
fn partition_with_gap(d: &mut Drawing, y0: f64, y1: f64) {
    for x in [14.75, 15.25] {
        line(d, "A-WALL", (x, 0.5), (x, y0));
        line(d, "A-WALL", (x, y1), (x, 15.5));
    }
    line(d, "A-WALL", (14.75, y0), (15.25, y0));
    line(d, "A-WALL", (14.75, y1), (15.25, y1));
}

fn build(d: Drawing, rows: Value, tags: &[(&str, f64, f64)]) -> (Session, Value) {
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let tags: Vec<Value> = tags.iter().map(|(m, x, y)| json!({"mark": m, "at": [x * 12.0, y * 12.0], "level": "L1"})).collect();
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}, {"layer": "A-DOOR", "role": "door"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "schedule": {"rows": rows, "tags": tags},
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    let built = s.execute("model.build", &json!({})).expect("build");
    (s, built)
}

/// The value of a build tag (`key:` prefix) on an entity.
fn tag_of(e: &Entity, key: &str) -> Option<Vec<f64>> {
    let v = e.common.xdata.iter().find_map(|t| t.value.strip_prefix(key))?;
    Some(v.split(',').filter_map(|x| x.parse().ok()).collect())
}

/// A box of a wall mesh (8 corners, as the build makes them): origin, along, across, length,
/// thickness, bottom, top.
type Box3 = (Vec2, Vec2, Vec2, f64, f64, f64, f64);

fn boxes(m: &Mesh) -> Vec<Box3> {
    m.vertices
        .as_chunks::<8>()
        .0
        .iter()
        .filter_map(|b| {
            let (a0, a1, a2) = (b[0].xy(), b[1].xy(), b[2].xy());
            let (l, t) = (a0.dist(a1), a1.dist(a2));
            (l > 1e-6 && t > 1e-6).then(|| (a0, (a1 - a0) * (1.0 / l), (a2 - a1) * (1.0 / t), l, t, b[0].z, b[4].z))
        })
        .collect()
}

fn inside(q: Vec2, z: f64, b: &Box3) -> bool {
    let (o, u, n, l, t, z0, z1) = *b;
    let (s, w) = (u.dot(q - o), n.dot(q - o));
    s > 0.25 && s < l - 0.25 && w > 0.25 && w < t - 0.25 && z > z0 && z < z1
}

struct Door {
    opening: (Vec2, Vec2),
    z: (f64, f64),
    swing: Option<[Vec2; 3]>,
}

fn doors(s: &Session) -> Vec<Door> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("door"))
        .filter_map(|e| {
            let o = tag_of(e, "opening:")?;
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let zs = m.vertices.iter().map(|v| v.z);
            let z = (zs.clone().fold(f64::INFINITY, f64::min), zs.fold(f64::NEG_INFINITY, f64::max));
            let swing = tag_of(e, "swing:").filter(|v| v.len() == 6).map(|v| [Vec2::new(v[0], v[1]), Vec2::new(v[2], v[3]), Vec2::new(v[4], v[5])]);
            Some(Door { opening: (Vec2::new(o[0], o[1]), Vec2::new(o[2], o[3])), z, swing })
        })
        .collect()
}

fn wall_boxes(s: &Session) -> Vec<Vec<Box3>> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| match &e.kind {
            EntityKind::Mesh(m) => Some(boxes(m)),
            _ => None,
        })
        .collect()
}

/// Whether a wall stands across `door`'s opening `z` above its floor (two or more of five points
/// along it inside one wall's body).
fn walled_at(s: &Session, door: &Door, z: f64) -> bool {
    let (a, b) = door.opening;
    let pts: Vec<Vec2> = [0.15, 0.3, 0.5, 0.7, 0.85].iter().map(|f| a + (b - a) * *f).collect();
    wall_boxes(s).iter().any(|bs| pts.iter().filter(|q| bs.iter().any(|bx| inside(**q, z, bx))).count() >= 2)
}

/// The doors a wall stands across 40" above the floor (a door over a sill: halfway up it).
fn in_solid_walls(s: &Session) -> usize {
    doors(s)
        .iter()
        .filter(|dr| {
            let z = if dr.z.0 > 1.0 { (dr.z.0 + dr.z.1) / 2.0 } else { dr.z.0 + 40.0 };
            walled_at(s, dr, z)
        })
        .count()
}

/// Walls shorter than 24" whose middle lies under a door swing (inside its quarter circle).
fn short_walls_under_swings(s: &Session) -> usize {
    let d = s.doc().unwrap();
    let mids: Vec<(Vec2, f64)> = d
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| match &e.kind {
            EntityKind::Mesh(m) if !m.vertices.is_empty() => {
                let (mut lo, mut hi) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
                for v in &m.vertices {
                    lo = Vec2::new(lo.x.min(v.x), lo.y.min(v.y));
                    hi = Vec2::new(hi.x.max(v.x), hi.y.max(v.y));
                }
                Some(((lo + hi) * 0.5, (hi.x - lo.x).max(hi.y - lo.y)))
            }
            _ => None,
        })
        .collect();
    let mut n = 0;
    for dr in doors(s) {
        let Some([c, open, shut]) = dr.swing else { continue };
        let r = c.dist(open);
        let (e1, e2) = (open - c, shut - c);
        for (m, len) in &mids {
            let v = *m - c;
            if *len < 24.0 && v.len() < r - 1.0 && e1.cross(v) * e1.cross(e2) > 0.0 && v.cross(e2) * e1.cross(e2) > 0.0 {
                n += 1;
            }
        }
    }
    n
}

fn width(dr: &Door) -> f64 {
    dr.opening.0.dist(dr.opening.1)
}

#[test]
fn a_wall_read_into_a_doors_opening_is_cut_with_it() {
    // A 3' door at y 12-15', hinged at the top jamb on the partition's east face, shutting south.
    // The partition's west face line runs on 9" past the bottom jamb into the opening (the
    // rated wall drawn over the partition, a second reading).
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    partition_with_gap(&mut d, 12.0, 15.0);
    line(&mut d, "A-WALL", (14.75, 12.0), (14.75, 12.75));
    line(&mut d, "A-WALL", (15.25, 12.0), (15.25, 12.75));
    line(&mut d, "A-DOOR", (15.25, 15.0), (18.25, 15.0));
    swing(&mut d, (15.25, 15.0), 36.0, 270.0);
    let (s, built) = build(d, json!([]), &[]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 1, "{built}");
    assert_eq!(in_solid_walls(&s), 0, "no wall across the door's opening: {built}");
}

#[test]
fn a_header_drawn_across_a_doors_opening_is_cut_with_the_door() {
    // The door's head drawn in plan across its opening as a short line pair (40" over a 36"
    // opening), on the partition's line and 1.5" off it, as plans draw a header or a soffit.
    for off in [0.0, 1.5 / 12.0] {
        let mut d = Drawing::new_imperial();
        shell(&mut d);
        partition_with_gap(&mut d, 12.0, 15.0);
        rect(&mut d, "A-WALL", 14.75 + off, 12.0 - 2.0 / 12.0, 15.25 + off, 15.0 + 2.0 / 12.0);
        line(&mut d, "A-DOOR", (15.25, 15.0), (18.25, 15.0));
        swing(&mut d, (15.25, 15.0), 36.0, 270.0);
        let (s, built) = build(d, json!([]), &[]);
        assert_eq!(doors(&s).len(), 1, "{built}");
        assert_eq!(in_solid_walls(&s), 0, "off {off}: no wall left across the door: {built}");
    }
}

#[test]
fn a_line_drawn_across_a_doors_opening_with_a_face_drawn_through_is_no_wall_there() {
    // The partition's west face broken for a 3' door at y 12-15' and its 2" frame jambs, its
    // east face drawn through; the door swings west, its leaf a 1.75" rectangle drawn open, and
    // a line drawn across the opening on the west face (where the leaf shuts, on into the far
    // jamb) stopping at the leaf: with the face drawn through it pairs into a 6" "wall" across
    // the door, clear of the wall's pieces (the jambs between).
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    let (j0, j1) = (12.0 - 2.0 / 12.0, 15.0 + 2.0 / 12.0);
    line(&mut d, "A-WALL", (14.75, 0.5), (14.75, j0));
    line(&mut d, "A-WALL", (14.75, j1), (14.75, 15.5));
    line(&mut d, "A-WALL", (15.25, 0.5), (15.25, 15.5));
    line(&mut d, "A-WALL", (14.75, j0), (15.25, j0));
    line(&mut d, "A-WALL", (14.75, j1), (15.25, j1));
    // The frame's jambs, and the rest, on one layer as a print's linework arrives.
    rect(&mut d, "A-WALL", 14.77, j0, 15.2, 12.0);
    rect(&mut d, "A-WALL", 14.77, 15.0, 15.2, j1);
    line(&mut d, "A-WALL", (14.76, j0), (14.76, 15.0 - 1.75 / 12.0));
    rect(&mut d, "A-WALL", 11.75, 15.0 - 1.75 / 12.0, 14.75, 15.0);
    swing(&mut d, (14.75, 15.0), 36.0, 180.0);
    let (s, built) = build(d, json!([]), &[]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 1, "{built}");
    assert_eq!(in_solid_walls(&s), 0, "no wall across the door: {built}");
}

#[test]
fn a_rated_wall_back_to_back_with_the_doors_wall_is_cut_through() {
    // The partition broken for its door, an 8" rated wall back to back with it on the west drawn
    // through: the door goes through both.
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    partition_with_gap(&mut d, 12.0, 15.0);
    line(&mut d, "A-WALL", (14.0833, 0.5), (14.0833, 15.5));
    line(&mut d, "A-DOOR", (15.25, 15.0), (18.25, 15.0));
    swing(&mut d, (15.25, 15.0), 36.0, 270.0);
    let (s, built) = build(d, json!([]), &[]);
    assert_eq!(doors(&s).len(), 1, "{built}");
    assert_eq!(in_solid_walls(&s), 0, "the rated wall is opened for the door too: {built}");
}

#[test]
fn a_counter_shutter_cuts_its_wall_between_sill_and_head_only() {
    // A partition drawn through, a coiling counter shutter scheduled and tagged by it.
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    for x in [14.75, 15.25] {
        line(&mut d, "A-WALL", (x, 0.5), (x, 15.5));
    }
    let rows = json!([{"kind": "door", "mark": "X1", "width_in": 126, "height_in": 58, "type": "COILING COUNTER SHUTTER"}]);
    let (s, built) = build(d, rows, &[("X1", 13.5, 8.0)]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 1, "{built}");
    let x1 = &ds[0];
    assert!((width(x1) - 126.0).abs() < 1.0, "the schedule's width: {}", width(x1));
    assert!(x1.z.0 > 30.0, "over a counter: {:?}", x1.z);
    assert_eq!(in_solid_walls(&s), 0, "the wall is opened between its sill and head: {built}");
    // Below the sill the wall stands (the counter's wall).
    assert!(walled_at(&s, x1, x1.z.0 / 2.0), "the wall stays under the counter: {:?}", x1.z);
}

#[test]
fn an_open_leaf_drawn_as_a_thin_rectangle_is_no_wall_and_does_not_turn_the_door() {
    // A 3' door at y 12-15' drawn open 90 degrees, its leaf a 2" rectangle out from the hinge.
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    partition_with_gap(&mut d, 12.0, 15.0);
    rect(&mut d, "A-DOOR", 15.25, 15.0, 18.25, 15.0 + 2.0 / 12.0);
    swing(&mut d, (15.25, 15.0), 36.0, 270.0);
    let (s, built) = build(d, json!([]), &[]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 1, "{built}");
    // Its opening lies in the partition (x = 15'), the leaf shutting along it.
    let (a, b) = ds[0].opening;
    assert!((a.x - 180.0).abs() < 4.0 && (b.x - 180.0).abs() < 4.0, "the opening in the partition, not along the leaf: {a:?} {b:?}");
    assert!((width(&ds[0]) - 36.0).abs() < 1.0, "{}", width(&ds[0]));
    assert_eq!(in_solid_walls(&s), 0, "{built}");
    // No wall along the leaf (a wall from the hinge out over the swing).
    let leaf_walls = wall_boxes(&s)
        .iter()
        .filter(|bs| bs.iter().any(|bx| inside(Vec2::new(200.0, 181.0), 40.0, bx) || inside(Vec2::new(200.0, 180.5), 40.0, bx)))
        .count();
    assert_eq!(leaf_walls, 0, "the leaf is no wall: {built}");
    assert_eq!(short_walls_under_swings(&s), 0, "{built}");
}

#[test]
fn two_doors_in_a_short_wall_keep_the_wall_and_both_open_in_it() {
    // A 9' (108") wall between two partitions at x = 10' and 19', two 3' doors in it, its pieces
    // 12" and 6"; each door drawn open 90 degrees with its leaf a 2" rectangle.
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    for x in [10.0, 19.0] {
        line(&mut d, "A-WALL", (x - 0.25, 0.5), (x - 0.25, 8.25));
        line(&mut d, "A-WALL", (x + 0.25, 0.5), (x + 0.25, 8.25));
        line(&mut d, "A-WALL", (x - 0.25, 8.25), (x + 0.25, 8.25));
    }
    // The 108" wall at y 8' (faces 7.75' and 8.25'): pieces 10.25-11.25, 14.25-15.25, 18.25-18.75.
    for (x0, x1) in [(10.25, 11.25), (14.25, 15.25), (18.25, 18.75)] {
        rect(&mut d, "A-WALL", x0, 7.75, x1, 8.25);
    }
    for hinge in [11.25, 15.25] {
        // Hinged at the piece's east end on the south face, opening south, the leaf open along x.
        rect(&mut d, "A-DOOR", hinge - 2.0 / 12.0, 7.75 - 3.0, hinge, 7.75);
        swing(&mut d, (hinge, 7.75), 36.0, 270.0);
    }
    let (s, built) = build(d, json!([]), &[]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 2, "{built}");
    for dr in &ds {
        let (a, b) = dr.opening;
        assert!((a.y - 96.0).abs() < 4.0 && (b.y - 96.0).abs() < 4.0, "each door opens in the 108\" wall (y 8'): {a:?} {b:?}");
    }
    assert_eq!(in_solid_walls(&s), 0, "{built}");
    assert_eq!(short_walls_under_swings(&s), 0, "{built}");
}

#[test]
fn a_scheduled_pair_drawn_with_one_swing_is_one_door_its_full_width() {
    // A 6'-0" opening at y 8-14' with one 3' leaf's swing drawn, tagged with a pair's mark.
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    partition_with_gap(&mut d, 8.0, 14.0);
    line(&mut d, "A-DOOR", (15.25, 14.0), (18.25, 14.0));
    swing(&mut d, (15.25, 14.0), 36.0, 270.0);
    let rows = json!([{"kind": "door", "mark": "P1", "width_in": 72, "height_in": 84, "type": "PAIR HM"}]);
    let (s, built) = build(d, rows, &[("P1", 17.0, 11.0)]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 1, "one door: {built}");
    assert!((width(&ds[0]) - 72.0).abs() < 1.0, "the pair's 72\", not one leaf's 36\": {}", width(&ds[0]));
    assert!(ds[0].swing.is_none(), "a pair (two leaves), not a single door");
    assert_eq!(in_solid_walls(&s), 0, "{built}");
}

#[test]
fn a_pair_whose_leaves_swing_to_either_side_is_one_door_of_two_leaves() {
    // A 6'-0" opening at y 8-14', the leaves meeting in the middle, one swinging east, one west.
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    partition_with_gap(&mut d, 8.0, 14.0);
    swing(&mut d, (15.25, 14.0), 36.0, 270.0);
    swing(&mut d, (14.75, 8.0), 36.0, 90.0);
    let (s, built) = build(d, json!([]), &[]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 1, "one opening, one door: {built}");
    assert!((width(&ds[0]) - 72.0).abs() < 1.0, "{}", width(&ds[0]));
    assert_eq!(in_solid_walls(&s), 0, "{built}");
}

#[test]
fn a_scheduled_pair_drawn_with_both_swings_is_one_door_its_full_width_and_its_rows_height() {
    // Q6874: a 6'-0" x 8'-0" pair whose two 3' leaves the plan draws, hinged at the jambs and
    // meeting in the middle, tagged nearer one leaf: one door of two leaves, never the tagged
    // leaf made a pair over the other drawn one.
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    partition_with_gap(&mut d, 8.0, 14.0);
    swing(&mut d, (15.25, 14.0), 36.0, 270.0);
    swing(&mut d, (15.25, 8.0), 36.0, 0.0);
    let rows = json!([{"kind": "door", "mark": "P2", "width_in": 72, "height_in": 96}]);
    let (s, built) = build(d, rows, &[("P2", 17.0, 12.5)]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 1, "one door: {built}");
    assert!((width(&ds[0]) - 72.0).abs() < 1.0, "the pair's 72\": {}", width(&ds[0]));
    assert!((ds[0].z.1 - 96.0).abs() < 0.5, "its row's 8'-0\" head: {:?}", ds[0].z);
    assert_eq!(in_solid_walls(&s), 0, "{built}");
}

/// The mark tag a build gave an element.
fn mark_of(s: &Session) -> Vec<Option<String>> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("door"))
        .map(|e| e.common.xdata.iter().find_map(|t| t.value.strip_prefix("mark:").map(str::to_string)))
        .collect()
}

#[test]
fn a_door_row_no_plan_tags_goes_to_the_one_untagged_door_of_its_size() {
    // Q6874: the schedule's 3'-0" x 8'-0" row D1 is tagged nowhere; the plan draws one 3' door
    // and no tag by it. The sizes agree and nothing else could be it: the door is D1, 8'-0" high.
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    partition_with_gap(&mut d, 8.0, 11.0);
    swing(&mut d, (15.25, 11.0), 36.0, 270.0);
    let rows =
        json!([{"kind": "door", "mark": "D1", "width_in": 36, "height_in": 96}, {"kind": "door", "mark": "D2", "width_in": 30, "height_in": 84}]);
    let (s, built) = build(d, rows.clone(), &[]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 1, "{built}");
    assert!((ds[0].z.1 - 96.0).abs() < 0.5, "D1's 8'-0\" head: {:?}", ds[0].z);
    assert_eq!(mark_of(&s), [Some("D1".to_string())]);
    // Two untagged doors of its size: either could be it, so neither is (unsure, as drawn).
    let mut d = Drawing::new_imperial();
    shell(&mut d);
    for x in [10.0, 20.0] {
        for xx in [x - 0.25, x + 0.25] {
            line(&mut d, "A-WALL", (xx, 0.5), (xx, 8.0));
            line(&mut d, "A-WALL", (xx, 11.0), (xx, 15.5));
        }
        line(&mut d, "A-WALL", (x - 0.25, 8.0), (x + 0.25, 8.0));
        line(&mut d, "A-WALL", (x - 0.25, 11.0), (x + 0.25, 11.0));
        swing(&mut d, (x + 0.25, 11.0), 36.0, 270.0);
    }
    let (s, built) = build(d, rows, &[]);
    let ds = doors(&s);
    assert_eq!(ds.len(), 2, "{built}");
    assert!(ds.iter().all(|dr| (dr.z.1 - 84.0).abs() < 0.5), "both as drawn: {:?}", ds.iter().map(|d| d.z).collect::<Vec<_>>());
    assert_eq!(mark_of(&s), [None, None]);
}
