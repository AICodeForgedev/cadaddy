//! Doors and windows stand in the same frame as the walls they cut (Q6825): a plan through PDF
//! (plotted, read back without layers, classified and built), each door's opening runs from its
//! drawn swing's hinge to the arc's closed end, each window's ends sit on its drawn jamb lines,
//! and each wall's faces on its drawn lines, all within 1/8 in, on walls along x and along y, at
//! two plot scales. No shift toward either axis between the openings and the walls.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{EntityKind, Space};
use cadaddy_engine::geom::Vec2;
use serde_json::json;

/// Openings land within this of their drawn lines (inches, real size).
const TOL_IN: f64 = 0.125;

fn layer(s: &mut Session, name: &str, lw: u16) {
    s.execute("layer.new", &json!({"name": name, "current": true, "lineweight": f64::from(lw) / 100.0})).unwrap();
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

/// A 40' x 20' box of 6" walls (inches), each side broken for one opening with its jambs closed:
/// a 36" door in the south wall (x 60-96) and in the west wall (y 100-136), each hung at its
/// lower jamb on the inside face with its swing and leaf; a 48" window in the north wall
/// (x 300-348) and in the east wall (y 80-128), each with a glazing line. A title and the scale
/// note `note` (the scale it is plotted at, as a printed sheet says).
fn plan(note: &str) -> Session {
    let mut s = Session::new();
    layer(&mut s, "WALLS", 70);
    for (a, b) in [
        ([0., 0.], [60., 0.]),
        ([96., 0.], [480., 0.]),
        ([6., 6.], [60., 6.]),
        ([96., 6.], [474., 6.]),
        ([0., 240.], [300., 240.]),
        ([348., 240.], [480., 240.]),
        ([6., 234.], [300., 234.]),
        ([348., 234.], [474., 234.]),
        ([0., 0.], [0., 100.]),
        ([0., 136.], [0., 240.]),
        ([6., 6.], [6., 100.]),
        ([6., 136.], [6., 234.]),
        ([480., 0.], [480., 80.]),
        ([480., 128.], [480., 240.]),
        ([474., 6.], [474., 80.]),
        ([474., 128.], [474., 234.]),
        // The jambs.
        ([60., 0.], [60., 6.]),
        ([96., 0.], [96., 6.]),
        ([300., 234.], [300., 240.]),
        ([348., 234.], [348., 240.]),
        ([0., 100.], [6., 100.]),
        ([0., 136.], [6., 136.]),
        ([474., 80.], [480., 80.]),
        ([474., 128.], [480., 128.]),
    ] {
        line(&mut s, a, b);
    }
    layer(&mut s, "THIN", 18);
    s.execute("arc", &json!({"center": [60, 6], "radius": 36, "start": 0, "end": 90})).unwrap();
    line(&mut s, [60., 6.], [60., 42.]);
    s.execute("arc", &json!({"center": [6, 100], "radius": 36, "start": 0, "end": 90})).unwrap();
    line(&mut s, [6., 100.], [42., 100.]);
    line(&mut s, [300., 237.], [348., 237.]);
    line(&mut s, [477., 80.], [477., 128.]);
    for (at, t, h) in [([100.0, 120.0], "OFFICE", 9.0), ([380.0, -70.0], "A101", 12.0), ([380.0, -90.0], "FLOOR PLAN", 6.0)] {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    }
    s.execute("text", &json!({"at": [0.0, -50.0], "text": format!("SCALE: {note} = 1'-0\""), "height": 6.0})).unwrap();
    s
}

/// The plan plotted at `scale` without layers, read back, classified (its spec drafted, its scale
/// from the sheet's note) and built.
fn built(src: &Session, scale: f64) -> Session {
    let opts = json!({"layers": false, "fit": false, "center": true, "scale": scale, "paper": "ANSI B", "landscape": true, "lineweights": true});
    let bytes = cadaddy_io::pdf::plot(src.doc().unwrap(), &Space::Model, &opts).unwrap();
    let (d, _) = cadaddy_io::pdf_read::read_json(&bytes, &json!({"scale": 1, "layers": "object", "layout": false})).unwrap();
    let mut s = Session::empty();
    s.open_drawing(d, "Imported", None);
    let r = s.execute("plan.classify", &json!({"draft": true})).unwrap();
    s.execute("bspec.set", &json!({"replace": true, "spec": r["spec"].clone()})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s
}

/// The built meshes made as `part`: their plan extents (x0, y0, x1, y1) and xdata strings.
fn made(s: &Session, part: &str) -> Vec<([f64; 4], Vec<String>)> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some(part))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for v in &m.vertices {
                b = [b[0].min(v.x), b[1].min(v.y), b[2].max(v.x), b[3].max(v.y)];
            }
            Some((b, e.common.xdata.iter().map(|t| t.value.clone()).collect()))
        })
        .collect()
}

/// The two points of a `tag:x0,y0,x1,y1…` xdata string.
fn tag_points(tags: &[String], tag: &str) -> Option<[Vec2; 2]> {
    let v: Vec<f64> = tags.iter().find_map(|t| t.strip_prefix(tag))?.split(',').filter_map(|x| x.parse().ok()).collect();
    match v.as_slice() {
        [x0, y0, x1, y1, ..] => Some([Vec2::new(*x0, *y0), Vec2::new(*x1, *y1)]),
        _ => None,
    }
}

#[test]
fn doors_and_windows_stand_on_their_drawn_jambs_like_the_walls() {
    // Each plot's note gives the scale it is plotted at: a sheet noted 1/4" but printed at 1/8"
    // reads half size (its 36" doors 18", narrower than any door, so built as none).
    for (scale, note) in [(0.25 / 12.0, "1/4\""), (0.125 / 12.0, "1/8\"")] {
        let s = built(&plan(note), scale);
        let d = s.doc().unwrap();
        // The sheet's frame from the drawing read back: the south door's swing (drawn about
        // (60, 6), 36" radius) gives the scale and the move from the plan as drawn.
        let arcs: Vec<(Vec2, f64, f64, f64)> = d
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Arc(a) => Some((a.center.xy(), a.radius, a.start, a.end)),
                _ => None,
            })
            .collect();
        assert_eq!(arcs.len(), 2, "scale {scale}: {arcs:?}");
        let south = arcs.iter().min_by(|a, b| a.0.y.total_cmp(&b.0.y)).unwrap();
        let k = south.1 / 36.0;
        let o = south.0 - Vec2::new(60.0, 6.0) * k;
        let at = |x: f64, y: f64| o + Vec2::new(x, y) * k;
        let near = |a: f64, b: f64| (a - b).abs() <= TOL_IN * k;

        // Walls: each built body's faces on the drawn face lines across it.
        let walls = made(&s, "wall");
        assert!(walls.len() >= 8, "scale {scale}: {} walls", walls.len());
        for (b, _) in &walls {
            let (along_x, lo, hi) = if b[2] - b[0] > b[3] - b[1] { (true, b[1], b[3]) } else { (false, b[0], b[2]) };
            let faces: &[(f64, f64)] = if along_x { &[(0.0, 6.0), (234.0, 240.0)] } else { &[(0.0, 6.0), (474.0, 480.0)] };
            let on = faces.iter().any(|&(f0, f1)| {
                let (p0, p1) = if along_x { (at(0.0, f0).y, at(0.0, f1).y) } else { (at(f0, 0.0).x, at(f1, 0.0).x) };
                near(lo, p0) && near(hi, p1)
            });
            assert!(on, "scale {scale}: a wall's faces off its drawn lines: {b:?}");
        }

        // Doors: the opening from the hinge to the closed end of the arc, the leaf hung there.
        let doors = made(&s, "door");
        assert_eq!(doors.len(), 2, "scale {scale}");
        for (hinge, closed) in [((60.0, 6.0), (96.0, 6.0)), ((6.0, 100.0), (6.0, 136.0))] {
            let (h, c) = (at(hinge.0, hinge.1), at(closed.0, closed.1));
            let along_x = (c - h).x.abs() > (c - h).y.abs();
            let door = doors
                .iter()
                .find(|(b, _)| b[0] - TOL_IN <= h.x.min(c.x) && b[2] + TOL_IN >= h.x.max(c.x) && b[1] - 6.0 * k <= h.y && b[3] + 6.0 * k >= h.y);
            let (b, tags) = door.unwrap_or_else(|| panic!("scale {scale}: no door at {h:?}: {doors:?}"));
            let [j0, j1] = tag_points(tags, "opening:").unwrap_or_else(|| panic!("scale {scale}: {tags:?}"));
            let (o0, o1, d0, d1, b0, b1) = if along_x {
                (j0.x.min(j1.x), j0.x.max(j1.x), h.x.min(c.x), h.x.max(c.x), b[0], b[2])
            } else {
                (j0.y.min(j1.y), j0.y.max(j1.y), h.y.min(c.y), h.y.max(c.y), b[1], b[3])
            };
            assert!(near(o0, d0) && near(o1, d1), "scale {scale}: opening {o0}..{o1} vs drawn {d0}..{d1}");
            assert!(near(b0, d0) && near(b1, d1), "scale {scale}: door body {b0}..{b1} vs drawn {d0}..{d1}");
        }

        // Windows: their ends on the jamb lines.
        let windows = made(&s, "window");
        assert_eq!(windows.len(), 2, "scale {scale}");
        for (j0, j1) in [((300.0, 237.0), (348.0, 237.0)), ((477.0, 80.0), (477.0, 128.0))] {
            let (p0, p1) = (at(j0.0, j0.1), at(j1.0, j1.1));
            let along_x = (p1 - p0).x.abs() > (p1 - p0).y.abs();
            let hit = windows.iter().find(|(b, _)| {
                if along_x {
                    near(b[0], p0.x) && near(b[2], p1.x) && b[1] <= p0.y && b[3] >= p0.y
                } else {
                    near(b[1], p0.y) && near(b[3], p1.y) && b[0] <= p0.x && b[2] >= p0.x
                }
            });
            assert!(hit.is_some(), "scale {scale}: no window between its jambs {p0:?}..{p1:?}: {windows:?}");
        }
    }
}
