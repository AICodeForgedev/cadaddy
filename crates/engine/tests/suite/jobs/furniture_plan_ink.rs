//! Q6835: a print set draws its furniture in the plan's own linework, on the one layer its walls
//! are read from. The build reads a closed outline inside a room at a furniture kind's size as
//! that furniture (and repeats a furnished room into the rooms of its type), but never a tag's
//! box (an outline holding a text) nor an outline in a stair or service room. A made-up plan only.

use crate::helper::serial;
use cadaddy_engine::Session;
use cadaddy_engine::doc::{Arc, Drawing, Entity, EntityKind, Handle, Line, LwPolyline};
use cadaddy_engine::geom::{PolyVertex, Vec2, Vec3};
use serde_json::{Value, json};

/// The plan's one layer of linework: the spec builds walls from it.
const INK: &str = "PLAN-LINES";

fn push(d: &mut Drawing, layer: &str, kind: EntityKind) -> Handle {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, kind);
    e.common.layer = layer.into();
    d.model.push(e);
    h
}

/// A line in feet.
fn line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    push(d, INK, EntityKind::Line(Line { a: p(a), b: p(b) }));
}

/// A closed rectangle, inches: its lower-left corner and size.
fn rect(d: &mut Drawing, x: f64, y: f64, w: f64, h: f64) -> Handle {
    let v = |x: f64, y: f64| PolyVertex { p: Vec2::new(x, y), bulge: 0.0, start_width: 0.0, end_width: 0.0 };
    push(
        d,
        INK,
        EntityKind::LwPolyline(LwPolyline {
            vertices: vec![v(x, y), v(x + w, y), v(x + w, y + h), v(x, y + h)],
            closed: true,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        }),
    )
}

fn room(d: &mut Drawing, x0: f64, y0: f64, x1: f64, y1: f64, gap: (f64, f64)) {
    line(d, (x0, y0), (gap.0, y0));
    line(d, (gap.1, y0), (x1, y0));
    line(d, (x0, y1), (x1, y1));
    line(d, (x0, y0), (x0, y1));
    line(d, (x1, y0), (x1, y1));
}

fn door(d: &mut Drawing, x0: f64, x1: f64) {
    line(d, (x0, -0.5), (x0, 0.0));
    line(d, (x1, -0.5), (x1, 0.0));
    line(d, (x0, -0.5), (x0, -0.5 - (x1 - x0)));
    push(
        d,
        INK,
        EntityKind::Arc(Arc {
            center: Vec3 { x: x0 * 12.0, y: -6.0, z: 0.0 },
            radius: (x1 - x0) * 12.0,
            start: 1.5 * std::f64::consts::PI,
            end: 0.0,
        }),
    );
}

/// Two studios 14 x 20 ft and a stair over a corridor, every line on the one layer; room
/// 9A1's furniture drawn in it: a bed, a nightstand; a tag's box with its text; a bed-sized
/// outline in the stair.
fn plan() -> Drawing {
    let mut d = Drawing::new_imperial();
    line(&mut d, (-0.5, -8.5), (50.5, -8.5));
    line(&mut d, (-0.5, 20.5), (50.5, 20.5));
    line(&mut d, (-0.5, -8.5), (-0.5, 20.5));
    line(&mut d, (50.5, -8.5), (50.5, 20.5));
    room(&mut d, 0.0, 0.0, 14.0, 20.0, (5.0, 8.0));
    room(&mut d, 14.5, 0.0, 28.5, 20.0, (19.5, 22.5));
    room(&mut d, 29.0, 0.0, 50.0, 20.0, (34.0, 37.0));
    line(&mut d, (0.0, -8.0), (50.0, -8.0));
    line(&mut d, (0.0, -8.0), (0.0, -0.5));
    line(&mut d, (50.0, -8.0), (50.0, -0.5));
    let mut at = 0.0;
    for (a, b) in [(5.0, 8.0), (19.5, 22.5), (34.0, 37.0)] {
        line(&mut d, (at, -0.5), (a, -0.5));
        door(&mut d, a, b);
        at = b;
    }
    line(&mut d, (at, -0.5), (50.0, -0.5));
    // Room 9A1 (0..168 x 0..240 in).
    rect(&mut d, 54.0, 120.0, 60.0, 80.0); // a bed
    rect(&mut d, 120.0, 180.0, 24.0, 18.0); // a nightstand
    rect(&mut d, 12.0, 20.0, 48.0, 18.0); // a tag's box (its text below)
    // The stair (348..600 in): a landing the size of a bed.
    rect(&mut d, 400.0, 60.0, 80.0, 60.0);
    d
}

fn text_on(s: &mut Session, layer: &str, at: [f64; 2], t: &str, height: f64) {
    if s.execute("layer.new", &json!({"name": layer, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": layer})).expect("layer");
    }
    s.execute("text", &json!({"at": at, "text": t, "height": height})).expect("text");
}

fn session() -> Session {
    let mut s = Session::empty();
    s.open_drawing(plan(), "Sample Building", None);
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-120, -240, 720, 360]}],
        "layers": [
            {"layer": INK, "role": "wall", "wall_type": "Partition"},
            {"layer": "A-ROOM-TAG", "role": "room_tag"}
        ],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "openings": {"enabled": true, "min_ft": 1.5, "max_ft": 16.0, "door_head_ft": 7.0, "window_head_ft": 7.0, "window_sill_ft": 3.0}
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    for (x, name, number) in [(7.0, "STUDIO", "9A1"), (21.5, "STUDIO", "9A2"), (39.5, "STAIR", "9A3"), (25.0, "CORRIDOR", "9A0")] {
        let y = if number == "9A0" { -4.0 } else { 10.0 };
        text_on(&mut s, "A-ROOM-TAG", [x * 12.0, (y + 1.0) * 12.0], name, 6.0);
        text_on(&mut s, "A-ROOM-TAG", [x * 12.0, (y - 1.0) * 12.0], number, 6.0);
    }
    // The tag in its box.
    text_on(&mut s, "A-ANNO", [24.0, 25.0], "T-1", 9.0);
    s
}

/// The built furniture: (kind tag, plan centre in inches).
fn furniture(s: &Session) -> Vec<(String, [f64; 2])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("furniture"))
        .filter_map(|e| {
            let kind = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("kind:").map(str::to_string)).unwrap_or_default();
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let n = m.vertices.len().max(1) as f64;
            Some((kind, [m.vertices.iter().map(|v| v.x).sum::<f64>() / n, m.vertices.iter().map(|v| v.y).sum::<f64>() / n]))
        })
        .collect()
}

#[test]
fn furniture_drawn_in_the_plans_own_linework_is_read_by_its_size_in_its_room() {
    let _g = serial();
    let mut s = session();
    let r = s.execute("model.build", &json!({})).expect("build");
    let f: Value = r["furniture"].clone();
    let built = furniture(&s);
    let near = |k: &str, x: f64, y: f64| built.iter().any(|(kind, c)| kind == k && (c[0] - x).abs() < 3.0 && (c[1] - y).abs() < 3.0);
    // Room 9A1: the bed and the nightstand, where they are drawn.
    assert!(near("bed", 84.0, 160.0), "the bed: {built:?} {f}");
    assert!(near("nightstand", 132.0, 189.0), "the nightstand: {built:?} {f}");
    // Room 9A2 (the same type, the same outline 174 in over) takes them, derived.
    let in_9a2 = |k: &str| built.iter().filter(|(kind, c)| kind == k && c[0] > 174.0 && c[0] < 342.0 && c[1] > 0.0 && c[1] < 240.0).count();
    assert_eq!((in_9a2("bed"), in_9a2("nightstand")), (1, 1), "repeated into 9A2: {built:?} {f}");
    assert_eq!(f["by_made"]["derived"], json!(2), "{f}");
    // Never the tag's box, nor the stair's landing.
    assert!(!built.iter().any(|(_, c)| c[0] < 70.0 && c[1] < 45.0), "the tag's box is no bench: {built:?}");
    assert!(!built.iter().any(|(_, c)| c[0] > 348.0), "nothing read in the stair: {built:?}");
    assert_eq!(built.len(), 4, "{built:?} {f}");
    assert!(f["notes"].to_string().contains("read as furniture by their size"), "{f}");
}
