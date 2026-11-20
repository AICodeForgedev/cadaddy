//! An opening's size text is its width along its own wall by its height (Q6827): a window in a
//! wall running along y is labelled with its width, never the wall's thickness (the box's x
//! extent), even where another wall's line passes within its width (a partition meeting the
//! outside wall beside it, a corner); the text always equals its width and height properties.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line, props};
use cadaddy_engine::geom::Vec3;
use serde_json::json;

/// A line on `layer`, inches.
fn line(d: &mut Drawing, layer: &str, a: (f64, f64), b: (f64, f64)) {
    let p = |(x, y): (f64, f64)| Vec3 { x, y, z: 0.0 };
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Line(Line { a: p(a), b: p(b) }));
    e.common.layer = layer.into();
    d.model.push(e);
}

/// Both faces of a wall from `a` to `b` (inches), `t` thick, its faces either side of the line
/// `a`–`b` on side `side` (1: the left, -1: the right, 0: centred), with a gap from `g0` to `g1`
/// along it (its jambs drawn), when given.
fn wall(d: &mut Drawing, a: (f64, f64), b: (f64, f64), t: f64, side: f64, gap: Option<(f64, f64)>) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = (dx / len, dy / len);
    let (nx, ny) = (-uy, ux);
    let (o0, o1) = if side > 0.0 {
        (0.0, t)
    } else if side < 0.0 {
        (-t, 0.0)
    } else {
        (-t / 2.0, t / 2.0)
    };
    let at = |s: f64, off: f64| (a.0 + ux * s + nx * off, a.1 + uy * s + ny * off);
    let pieces = match gap {
        Some((g0, g1)) => vec![(0.0, g0), (g1, len)],
        None => vec![(0.0, len)],
    };
    for (s0, s1) in pieces {
        line(d, "A-WALL", at(s0, o0), at(s1, o0));
        line(d, "A-WALL", at(s0, o1), at(s1, o1));
    }
    if let Some((g0, g1)) = gap {
        line(d, "A-WALL", at(g0, o0), at(g0, o1));
        line(d, "A-WALL", at(g1, o0), at(g1, o1));
    }
}

/// A 40' x 20' building (inches) of `t`" outside walls: a 6' window gap in the south wall (x
/// 120-192, along x) and one in the east wall (y 84-156, along y), each with tag W7 printed
/// outside it. With `partition`, 4 7/8" partitions (drawn before the outside walls) meet the
/// outside walls' inside faces at the windows' jambs, their lines 2 1/2" past them (a room's side
/// wall against its window, as a guest room's demising wall is). They are built through to the
/// outside face, so each one's length passes its window's middle within the window's width.
/// With `door`, a partition with a 3' door in it.
fn building(t: f64, partition: bool, door: bool) -> Session {
    let mut d = Drawing::new_imperial();
    let (w, h) = (480.0, 240.0);
    if partition {
        wall(&mut d, (w - t, 158.5), (240.0, 158.5), 4.875, 0.0, None);
        wall(&mut d, (194.5, t), (194.5, 150.0), 4.875, 0.0, None);
    }
    // Outside faces on the building's outline, inside faces `t` in.
    wall(&mut d, (0.0, 0.0), (w, 0.0), t, 1.0, Some((120.0, 192.0)));
    wall(&mut d, (w, 0.0), (w, h), t, 1.0, Some((84.0, 156.0)));
    wall(&mut d, (w, h), (0.0, h), t, 1.0, None);
    wall(&mut d, (0.0, h), (0.0, 0.0), t, 1.0, None);
    if door {
        // A partition along y at x 300 with a 3' door gap (y 100-136), its jambs drawn.
        wall(&mut d, (300.0, t), (300.0, h - t), 4.875, 0.0, Some((100.0 - t, 136.0 - t)));
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    if door {
        // Its swing: hinged at the gap's start, a 3' leaf.
        s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).expect("layer");
        s.execute("arc", &json!({"center": [302.4375, 100.0], "radius": 36.0, "start": 0.0, "end": 90.0})).expect("swing");
    }
    s.execute("layer.new", &json!({"name": "A-ANNO", "current": true})).expect("layer");
    s.execute("text", &json!({"at": [150.0, -30.0], "text": "W7", "height": 6})).expect("tag");
    s.execute("text", &json!({"at": [w + 24.0, 118.0], "text": "W7", "height": 6})).expect("tag");
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Exterior"}],
        "wall_types": [{"name": "Exterior", "thickness_in": t}],
        "schedule": {"rows": [{"kind": "window", "mark": "W7", "width_in": 72, "height_in": 60, "sill_ft": 3}]},
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s.execute("bim.props.fill", &json!({})).expect("fill");
    s
}

/// The built walls' plan boxes (x0, y0, x1, y1), in model order, for a failure's message.
fn wall_boxes(s: &Session) -> Vec<[f64; 4]> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| match &e.kind {
            EntityKind::Mesh(m) => {
                let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                for v in &m.vertices {
                    b = [b[0].min(v.x), b[1].min(v.y), b[2].max(v.x), b[3].max(v.y)];
                }
                Some(b.map(|x| (x * 100.0).round() / 100.0))
            }
            _ => None,
        })
        .collect()
}

/// Each built window (or door): (its box's x and y extents, its size text, its width property in
/// inches, its width_ft and height_ft properties).
fn windows(s: &Session) -> Vec<([f64; 2], String, f64, f64, f64)> {
    openings(s, "window")
}

fn openings(s: &Session, part: &str) -> Vec<([f64; 2], String, f64, f64, f64)> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some(part))
        .map(|e| {
            let ps = props::read(&e.common.xdata);
            let text = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
            let num = |k: &str| text(k).trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().unwrap_or(f64::NAN);
            let ext = match &e.kind {
                EntityKind::Mesh(m) => {
                    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
                    for v in &m.vertices {
                        lo = [lo[0].min(v.x), lo[1].min(v.y)];
                        hi = [hi[0].max(v.x), hi[1].max(v.y)];
                    }
                    [hi[0] - lo[0], hi[1] - lo[1]]
                }
                _ => [f64::NAN; 2],
            };
            (ext, text("size"), num("width"), num("width_ft"), num("height_ft"))
        })
        .collect()
}

/// `6-0` style feet-inches text in feet.
fn ft(text: &str) -> f64 {
    let (f, i) = text.trim().split_once('-').expect("feet-inches");
    f.parse::<f64>().expect("feet") + i.parse::<f64>().expect("inches") / 12.0
}

fn check(t: f64, partition: bool) {
    let s = building(t, partition, false);
    let ws = windows(&s);
    assert_eq!(ws.len(), 2, "the two tagged windows (t {t}, partition {partition}): {ws:?}");
    let along_y = ws.iter().filter(|w| w.0[1] > w.0[0]).count();
    assert_eq!(along_y, 1, "one window in the wall along y: {ws:?}");
    for (ext, size, width_in, width_ft, height_ft) in &ws {
        let (sw, sh) = size.split_once(" x ").unwrap_or_else(|| panic!("size text {size:?}: {ws:?}"));
        assert_eq!(size, "6-0 x 5-0", "6' x 5' along its own wall (box {ext:?}, t {t}, partition {partition}): {ws:?}; walls {:?}", wall_boxes(&s));
        assert!((ft(sw) - width_ft).abs() < 1.0 / 24.0 && (ft(sh) - height_ft).abs() < 1.0 / 24.0, "the text is its width/height: {ws:?}");
        assert!((width_in / 12.0 - width_ft).abs() < 1.0 / 24.0, "width and width_ft agree: {ws:?}");
    }
}

#[test]
fn a_window_in_a_wall_along_y_is_sized_along_its_wall() {
    check(9.25, false);
    check(14.0, false);
}

#[test]
fn a_wall_meeting_the_outside_wall_beside_a_window_is_not_its_host() {
    check(9.25, true);
}

/// A door's box holds its leaf standing open (about as deep as wide): its size text and width
/// property are both its width between its jambs.
#[test]
fn a_doors_size_and_width_are_between_its_jambs() {
    let s = building(9.25, false, true);
    let doors = openings(&s, "door");
    assert_eq!(doors.len(), 1, "the gap is a door: {doors:?}; walls {:?}", wall_boxes(&s));
    let (ext, size, width_in, width_ft, height_ft) = &doors[0];
    let (sw, sh) = size.split_once(" x ").unwrap_or_else(|| panic!("size text {size:?}: {doors:?}"));
    assert_eq!(sw, "3-0", "3' between its jambs (box {ext:?}): {doors:?}");
    assert!((ft(sw) - width_ft).abs() < 1.0 / 24.0 && (ft(sh) - height_ft).abs() < 1.0 / 24.0, "the text is its width/height: {doors:?}");
    assert!((width_in - 36.0).abs() < 0.5, "its width property is between its jambs, not its box with the leaf open: {doors:?}");
}
