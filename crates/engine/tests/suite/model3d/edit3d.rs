//! 3D editing (Q61): 3DMOVE, 3DROTATE, 3DSCALE with axis constraints, 3DALIGN, 3DMIRROR, 3DARRAY,
//! 3D object snaps (vertex, midpoint, face centre, nearest, perpendicular), points in space at
//! the prompts, and dynamic UCS drawing on a face. Q5154: 3DMOVE and 3DSCALE held to the XY, YZ
//! or ZX plane, and `@dx,dy,dz` from the point last clicked.

use cadaddy_engine::doc::{EntityKind, Handle};
use cadaddy_engine::geom::{Vec2, Vec3};
use cadaddy_engine::snap3::Snap3Kind;
use cadaddy_engine::{Input, Session};
use serde_json::{Value, json};

fn session() -> Session {
    let mut s = Session::new();
    s.viewport_px = (1000.0, 800.0);
    s
}

fn handle(v: &Value) -> Handle {
    Handle::parse_hex(v["handle"].as_str().or_else(|| v["handles"][0].as_str()).unwrap_or_else(|| panic!("{v}"))).unwrap()
}

/// A 10 cube at the origin.
fn cube(s: &mut Session) -> Handle {
    handle(&s.execute("box", &json!({ "corner": [0, 0, 0], "length": 10 })).unwrap())
}

fn bounds(s: &mut Session, h: Handle) -> (Vec3, Vec3) {
    let r = s.execute("massprop", &json!({ "handles": [h.hex()] })).unwrap();
    let b = &r["solids"][0]["boundingBox"];
    let v = |i: usize| Vec3::new(b[i][0].as_f64().unwrap(), b[i][1].as_f64().unwrap(), b[i][2].as_f64().unwrap());
    (v(0), v(1))
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).len() < 1e-6
}

#[test]
fn move_rotate_scale_in_space() {
    let mut s = session();
    let b = cube(&mut s);
    let c = handle(&s.execute("circle", &json!({ "center": [50, 0], "radius": 2 })).unwrap());
    s.execute("3dmove", &json!({ "handles": [b.hex(), c.hex()], "delta": [0, 0, 5] })).unwrap();
    assert!(near(bounds(&mut s, b).0, Vec3::new(0.0, 0.0, 5.0)));
    assert!(matches!(&s.doc().unwrap().entity(c).unwrap().kind, EntityKind::Circle(cc) if cc.center.z == 5.0));
    // A quarter turn about X through the origin: the cube now spans y −15…−5 and z 0…10; the
    // circle can't tilt and stays.
    let r = s.execute("3drotate", &json!({ "handles": [b.hex(), c.hex()], "base": [0, 0, 0], "axis": "x", "angle": 90 })).unwrap();
    assert_eq!(r["unchanged"], 1, "{r}");
    let (lo, hi) = bounds(&mut s, b);
    assert!(near(lo, Vec3::new(0.0, -15.0, 0.0)) && near(hi, Vec3::new(10.0, -5.0, 10.0)), "{lo:?} {hi:?}");
    // Stretched along Z only.
    s.execute("3dscale", &json!({ "handles": [b.hex()], "base": [0, 0, 0], "factor": 2, "axis": "z" })).unwrap();
    let (lo, hi) = bounds(&mut s, b);
    assert!(near(lo, Vec3::new(0.0, -15.0, 0.0)) && near(hi, Vec3::new(10.0, -5.0, 20.0)), "{lo:?} {hi:?}");
    let v = s.execute("massprop", &json!({ "handles": [b.hex()] })).unwrap()["solids"][0]["volume"].as_f64().unwrap();
    assert!((v - 2000.0).abs() < 1e-6);
    s.undo().unwrap();
    assert!(near(bounds(&mut s, b).1, Vec3::new(10.0, -5.0, 10.0)));
}

#[test]
fn align_mirror_and_array() {
    let mut s = session();
    let b = cube(&mut s);
    // The cube's corner edge onto a new place, stood up: x → z.
    s.execute(
        "3dalign",
        &json!({ "handles": [b.hex()], "source": [[0, 0, 0], [10, 0, 0], [0, 10, 0]], "dest": [[100, 0, 0], [100, 0, 10], [100, 10, 0]] }),
    )
    .unwrap();
    let (lo, hi) = bounds(&mut s, b);
    assert!(near(lo, Vec3::new(90.0, 0.0, 0.0)) && near(hi, Vec3::new(100.0, 10.0, 10.0)), "{lo:?} {hi:?}");
    // Mirrored in the XY plane at z = 0: a copy below.
    let r = s.execute("3dmirror", &json!({ "handles": [b.hex()], "plane": "xy", "point": [0, 0, 0] })).unwrap();
    let m = handle(&r);
    let (lo, _) = bounds(&mut s, m);
    assert!(near(lo, Vec3::new(90.0, 0.0, -10.0)), "{lo:?}");
    // A 2 × 2 × 2 array: 7 copies; polar 4 about Z: 3 more.
    let mut t = session();
    let c = cube(&mut t);
    let r = t
        .execute(
            "3darray",
            &json!({ "handles": [c.hex()], "rows": 2, "columns": 2, "levels": 2, "rowSpacing": 20, "columnSpacing": 20, "levelSpacing": 20 }),
        )
        .unwrap();
    assert_eq!(r["copies"], 7);
    let r = t.execute("3darray", &json!({ "handles": [c.hex()], "polar": { "count": 4, "center": [-50, 0, 0], "axisEnd": [-50, 0, 1] } })).unwrap();
    assert_eq!(r["copies"], 3);
    assert!(t.execute("3darray", &json!({ "handles": [c.hex()], "rows": 1000, "columns": 1000 })).is_err());
}

#[test]
fn the_prompts_take_points_in_space_and_axes() {
    let mut s = session();
    let b = cube(&mut s);
    // 3DMOVE: base typed in space, held to Z, a distance.
    s.set_selection(vec![b]);
    s.cmdline("3dmove").unwrap();
    s.cmdline("0,0,0").unwrap();
    let p = s.current_prompt().unwrap();
    assert!(p.point3 && p.gizmo.is_some());
    s.cmdline("Z").unwrap();
    assert_eq!(s.current_prompt().unwrap().gizmo.unwrap().axis, Some(2));
    s.cmdline("7").unwrap();
    assert!(near(bounds(&mut s, b).0, Vec3::new(0.0, 0.0, 7.0)));
    // 3DROTATE about X by 90.
    s.set_selection(vec![b]);
    s.cmdline("3drotate").unwrap();
    s.cmdline("0,0,0").unwrap();
    s.cmdline("X").unwrap();
    s.cmdline("90").unwrap();
    let (_, hi) = bounds(&mut s, b);
    assert!(near(hi, Vec3::new(10.0, -7.0, 10.0)), "{hi:?}");
    // LINE keeps the heights typed.
    s.cmdline("line").unwrap();
    s.cmdline("0,0,5").unwrap();
    s.cmdline("10,0,8").unwrap();
    s.cmdline("").unwrap();
    assert!(s.doc().unwrap().model.iter().any(|e| matches!(&e.kind, EntityKind::Line(l) if l.a.z == 5.0 && l.b.z == 8.0)));
}

#[test]
fn snaps_in_space() {
    let mut s = session();
    cube(&mut s);
    s.cmdline("line").unwrap();
    // From above at the corner (10, 10): the top corner (nearer the viewer).
    let v = s.osnap3_at(Vec2::new(10.0, 10.0)).unwrap();
    assert_eq!(v.kind, Snap3Kind::Vertex);
    assert!(near(v.at, Vec3::new(10.0, 10.0, 10.0)), "{v:?}");
    // The middle of the top's edge, and the top's centre.
    assert!(s.osnap3_at(Vec2::new(5.0, 0.0)).is_some_and(|m| m.kind == Snap3Kind::Midpoint && near(m.at, Vec3::new(5.0, 0.0, 10.0))));
    let c = s.osnap3_at(Vec2::new(5.0, 5.0)).unwrap();
    assert!(c.kind == Snap3Kind::Center && near(c.at, Vec3::new(5.0, 5.0, 10.0)), "{c:?}");
    // Nearest on a face, with only that snap on.
    s.execute("3dosnap", &json!({ "modes": ["nearest"] })).unwrap();
    let n = s.osnap3_at(Vec2::new(3.0, 4.0)).unwrap();
    assert!(n.kind == Snap3Kind::Nearest && near(n.at, Vec3::new(3.0, 4.0, 10.0)));
    // Off: nothing.
    s.execute("3dosnap", &json!({ "on": false })).unwrap();
    assert!(s.osnap3_at(Vec2::new(10.0, 10.0)).is_none());
    // Dynamic UCS: in a 3D view, LINE's points land on the face under the cursor.
    s.execute("3dosnap", &json!({ "on": true, "modes": [] })).unwrap();
    s.cancel();
    s.execute("view.seiso", &json!({})).unwrap();
    s.cmdline("line").unwrap();
    let proj = s.state().unwrap().projection().unwrap();
    let on_top = proj.project(Vec3::new(4.0, 6.0, 10.0));
    let f = s.osnap3_at(on_top).unwrap();
    assert!(f.kind == Snap3Kind::OnFace && near(f.at, Vec3::new(4.0, 6.0, 10.0)), "{f:?}");
}

fn volume(s: &mut Session, h: Handle) -> f64 {
    s.execute("massprop", &json!({ "handles": [h.hex()] })).unwrap()["solids"][0]["volume"].as_f64().unwrap()
}

#[test]
fn move_held_to_a_plane_at_the_prompts() {
    let mut s = session();
    let b = cube(&mut s);
    s.set_selection(vec![b]);
    s.cmdline("3dmove").unwrap();
    s.cmdline("0,0,0").unwrap();
    s.cmdline("XY").unwrap();
    let g = s.current_prompt().unwrap().gizmo.unwrap();
    assert_eq!((g.plane, g.axis), (Some(0), None));
    // The typed point's height is across the plane: dropped.
    s.cmdline("@3,4,9").unwrap();
    let (lo, hi) = bounds(&mut s, b);
    assert_eq!((lo.x, lo.y, lo.z), (3.0, 4.0, 0.0), "{lo:?}");
    assert!(near(hi, Vec3::new(13.0, 14.0, 10.0)), "{hi:?}");
    // A plane and an axis let go of each other; the same keyword again lets go of the plane.
    s.set_selection(vec![b]);
    s.cmdline("3dmove").unwrap();
    s.cmdline("0,0,0").unwrap();
    s.cmdline("ZX").unwrap();
    s.cmdline("Z").unwrap();
    let g = s.current_prompt().unwrap().gizmo.unwrap();
    assert_eq!((g.plane, g.axis), (None, Some(2)));
    s.cmdline("YZ").unwrap();
    let g = s.current_prompt().unwrap().gizmo.unwrap();
    assert_eq!((g.plane, g.axis), (Some(1), None));
    s.cmdline("YZ").unwrap();
    assert_eq!(s.current_prompt().unwrap().gizmo.unwrap().plane, None);
    s.cancel();
    // 3DROTATE turns about axes only.
    s.set_selection(vec![b]);
    s.cmdline("3drotate").unwrap();
    s.cmdline("0,0,0").unwrap();
    assert!(!s.current_prompt().unwrap().keywords.iter().any(|k| k == "XY"));
    s.cancel();
}

#[test]
fn a_click_held_to_a_plane_lands_where_the_view_ray_meets_it() {
    let mut s = session();
    let b = cube(&mut s);
    s.execute("view.seiso", &json!({})).unwrap();
    s.set_selection(vec![b]);
    s.cmdline("3dmove").unwrap();
    s.cmdline("0,0,0").unwrap();
    s.cmdline("ZX").unwrap();
    // The click (2, 3) on the XY plane, looking from the south-east (1, −1, 1): its ray meets
    // the plane y = 0 at (5, 0, 3).
    s.input(Input::Point(Vec2::new(2.0, 3.0))).unwrap();
    let (lo, _) = bounds(&mut s, b);
    assert!(near(lo, Vec3::new(5.0, 0.0, 3.0)), "{lo:?}");
}

#[test]
fn moves_and_scales_held_to_a_plane_by_name() {
    let mut s = session();
    let b = cube(&mut s);
    let r = s.execute("3dscale", &json!({ "handles": [b.hex()], "base": [0, 0, 0], "factor": 2, "plane": "xy" })).unwrap();
    assert_eq!(r["scaled"], 1, "{r}");
    let (lo, hi) = bounds(&mut s, b);
    assert!(near(lo, Vec3::ZERO) && near(hi, Vec3::new(20.0, 20.0, 10.0)), "{lo:?} {hi:?}");
    // ×4 (massprop's sum rounds in the last bit).
    let v = volume(&mut s, b);
    assert!((v - 4000.0).abs() < 1e-9, "{v}");
    // In the YZ plane about a base off the origin: x stays, y and z halve towards the base.
    s.execute("3dscale", &json!({ "handles": [b.hex()], "base": [0, 20, 10], "factor": 0.5, "plane": "yz" })).unwrap();
    let (lo, hi) = bounds(&mut s, b);
    assert!(near(lo, Vec3::new(0.0, 10.0, 5.0)) && near(hi, Vec3::new(20.0, 20.0, 10.0)), "{lo:?} {hi:?}");
    // A move held to ZX drops its Y; base and to too.
    s.execute("3dmove", &json!({ "handles": [b.hex()], "delta": [1, 50, 2], "plane": "zx" })).unwrap();
    assert!(near(bounds(&mut s, b).0, Vec3::new(1.0, 10.0, 7.0)));
    s.execute("3dmove", &json!({ "handles": [b.hex()], "base": [5, 5, 5], "to": [5, 9, 9], "plane": "xy" })).unwrap();
    assert!(near(bounds(&mut s, b).0, Vec3::new(1.0, 14.0, 7.0)));
    // Not a plane, or a plane with an axis: refused, nothing changed.
    assert!(s.execute("3dmove", &json!({ "handles": [b.hex()], "delta": [1, 0, 0], "plane": "xz" })).is_err());
    assert!(s.execute("3dscale", &json!({ "handles": [b.hex()], "base": [0, 0, 0], "factor": 2, "plane": "xy", "axis": "z" })).is_err());
    assert!(near(bounds(&mut s, b).0, Vec3::new(1.0, 14.0, 7.0)));
    // At the prompts: 3DSCALE held to XY.
    let mut t = session();
    let c = cube(&mut t);
    t.set_selection(vec![c]);
    t.cmdline("3dscale").unwrap();
    t.cmdline("0,0,0").unwrap();
    t.cmdline("XY").unwrap();
    assert_eq!(t.current_prompt().unwrap().gizmo.unwrap().plane, Some(0));
    t.cmdline("3").unwrap();
    let (lo, hi) = bounds(&mut t, c);
    assert!(near(lo, Vec3::ZERO) && near(hi, Vec3::new(30.0, 30.0, 10.0)), "{lo:?} {hi:?}");
}

#[test]
fn a_relative_point_follows_the_point_last_clicked() {
    let mut s = session();
    // A point in space typed first, then a plain click: `@` is from the click.
    s.cmdline("line").unwrap();
    s.cmdline("0,0,7").unwrap();
    s.cancel();
    s.cmdline("line").unwrap();
    s.input(Input::Point(Vec2::new(20.0, 0.0))).unwrap();
    s.cmdline("@0,0,5").unwrap();
    s.cmdline("").unwrap();
    let made: Vec<_> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a, l.b)),
            _ => None,
        })
        .collect();
    assert_eq!(made, vec![(Vec3::new(20.0, 0.0, 0.0), Vec3::new(20.0, 0.0, 5.0))]);
    // At a 3D edit's second prompt a click lands at the base point's height, and so does the
    // last point.
    let b = cube(&mut s);
    s.set_selection(vec![b]);
    s.cmdline("3dmove").unwrap();
    s.cmdline("0,0,10").unwrap();
    s.input(Input::Point(Vec2::new(5.0, 0.0))).unwrap();
    assert!(near(bounds(&mut s, b).0, Vec3::new(5.0, 0.0, 0.0)));
    assert_eq!(s.last_point3, Vec3::new(5.0, 0.0, 10.0));
}
