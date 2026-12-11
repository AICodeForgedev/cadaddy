//! A thing set through a wall owns its cut (Q6989): a through-wall unit's sleeve, a louver or a
//! scupper whose body passes through a wall's or parapet's whole thickness leaves the body open at
//! its outline and closed round it, like a window. `bim.walls.recut` cuts it (and every command
//! that adds, moves or erases one), a later re-cut keeps it, and the wall's trade pieces are not
//! laid again for it. Made-up building only.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::{APP, made_as};
use cadaddy_engine::doc::{Entity, EntityKind, Handle, Mesh, RawTag, props};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

/// The wall: along y = 0 from x 0 to 240 (inches), 6.5" thick, 10' high.
const LEN: f64 = 240.0;
const T: f64 = 6.5;

fn exterior() -> Value {
    json!({
        "tag": "X1", "description": "EXTERIOR WALL", "external": true, "source": "sample legend, mark X1",
        "layers": [
            {"material": "1/2\" wood structural panel sheathing", "thickness_in": 0.5, "category": "sheathing", "side": "side1"},
            {"material": "2x6 wood studs @ 16\" o.c.", "thickness_in": 5.5, "category": "framing", "side": "core"},
            {"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board", "side": "side2"}
        ]
    })
}

fn add(s: &mut Session, v: Value) -> Handle {
    let r = s.execute("element.add", &v).unwrap_or_else(|e| panic!("{v}: {e}"));
    let h = r["element"]["handle"].as_str().unwrap_or_else(|| panic!("{r}"));
    Handle::parse_hex(h).unwrap_or_else(|| panic!("{h}"))
}

/// A one-storey building with no plan: a through-wall unit (42" wide, 16" high, 1'-6" over the
/// floor, 20" deep: through the wall and out both faces) at x 99-141, then the wall placed through
/// it, so the wall is built solid there as a model drawn before this pass was.
fn storey() -> (Session, Handle, Handle) {
    let mut s = Session::new();
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]}],
        "wall_types": [{"name": "X1", "thickness_in": T, "from": "pairs", "assembly": exterior()}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let unit = add(
        &mut s,
        json!({"family": "equipment", "kind": "ptac", "level": "L1", "at": [120.0, 0.0], "size_in": [42.0, 20.0, 16.0], "bottom_ft": 1.5}),
    );
    let wall = add(&mut s, json!({"family": "wall", "level": "L1", "start": [0.0, 0.0], "end": [LEN, 0.0], "type": "X1", "size_in": [T]}));
    (s, wall, unit)
}

/// `p` inside the closed mesh `m`: a ray straight up from it crosses its faces an odd number of
/// times.
fn inside(m: &Mesh, p: Vec3) -> bool {
    let mut crossings = 0;
    for f in &m.faces {
        let vs: Vec<Vec3> = f.v.iter().filter_map(|&i| m.vertices.get(i as usize).copied()).collect();
        for k in 1..vs.len().saturating_sub(1) {
            let (a, b, c) = (vs[0], vs[k], vs[k + 1]);
            let det = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
            if det.abs() < 1e-9 {
                continue;
            }
            let u = ((p.x - a.x) * (c.y - a.y) - (c.x - a.x) * (p.y - a.y)) / det;
            let v = ((b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y)) / det;
            if u >= 0.0 && v >= 0.0 && u + v < 1.0 && a.z + u * (b.z - a.z) + v * (c.z - a.z) > p.z {
                crossings += 1;
            }
        }
    }
    crossings % 2 == 1
}

fn body(s: &Session, h: Handle) -> Mesh {
    match s.doc().expect("doc").model.get(h).map(|e| e.kind.clone()) {
        Some(EntityKind::Mesh(m)) => m,
        other => panic!("{h:?} is a mesh: {other:?}"),
    }
}

/// The points of a grid over `x0..x1` by `z0..z1` (1" in from its edges) on the line `y` that stand
/// in the body of `h`.
fn solid_in(s: &Session, h: Handle, y: f64, (x0, x1): (f64, f64), (z0, z1): (f64, f64)) -> Vec<(f64, f64)> {
    let m = body(s, h);
    let mut out = Vec::new();
    for i in 0..=8 {
        for j in 0..=4 {
            let x = x0 + 1.0 + (x1 - x0 - 2.0) * f64::from(i) / 8.0;
            let z = z0 + 1.0 + (z1 - z0 - 2.0) * f64::from(j) / 4.0;
            if inside(&m, Vec3 { x, y: y + 0.13, z }) {
                out.push((x, z));
            }
        }
    }
    out
}

/// The wall is open through the unit's outline (x `a..b`, z 18-34) and solid round it.
fn assert_open_at(s: &Session, wall: Handle, (a, b): (f64, f64), what: &str) {
    let open = solid_in(s, wall, 0.0, (a, b), (18.0, 34.0));
    assert!(open.is_empty(), "{what}: no wall body inside the unit's outline x {a}-{b}, z 18-34; solid at {open:?}");
    for (x0, x1, z0, z1) in [(a - 12.0, a - 0.5, 18.0, 34.0), (b + 0.5, b + 12.0, 18.0, 34.0), (a, b, 2.0, 17.5), (a, b, 34.5, 60.0)] {
        let n = solid_in(s, wall, 0.0, (x0, x1), (z0, z1)).len();
        assert_eq!(n, 45, "{what}: the wall stands solid round the unit at x {x0}-{x1}, z {z0}-{z1}");
    }
}

fn assert_solid_at(s: &Session, wall: Handle, (a, b): (f64, f64), what: &str) {
    let n = solid_in(s, wall, 0.0, (a, b), (18.0, 34.0)).len();
    assert_eq!(n, 45, "{what}: the wall is solid at x {a}-{b} where no unit stands");
}

/// Every trade piece of the model: handle and its body, sorted.
fn pieces(s: &Session) -> Vec<(Handle, String)> {
    let d = s.doc().expect("doc");
    let mut out: Vec<(Handle, String)> =
        d.model.iter().filter(|e| made_as(e).as_deref() == Some("atom")).map(|e| (e.handle, format!("{:?}", e.kind))).collect();
    out.sort_by_key(|p| p.0);
    out
}

fn kept_cuts(s: &Session, wall: Handle) -> Vec<[f64; 6]> {
    let d = s.doc().expect("doc");
    let e = d.model.get(wall).expect("wall");
    let kept: Value =
        props::read(&e.common.xdata).get("through_openings").map(|p| serde_json::from_str(&p.text()).expect("cuts")).unwrap_or_default();
    serde_json::from_value(kept["cuts"].clone()).unwrap_or_default()
}

#[test]
fn a_through_wall_unit_is_cut_out_of_its_wall_and_the_cut_is_kept() {
    let (mut s, wall, unit) = storey();
    // As drawn before this pass: the wall solid behind the unit.
    assert_solid_at(&s, wall, (99.0, 141.0), "as placed");
    s.execute("bim.atoms.build", &json!({})).expect("atoms");
    let laid = pieces(&s);
    assert!(laid.len() > 20, "the wall's pieces are laid: {}", laid.len());
    let r = s.execute("bim.walls.recut", &json!({})).expect("recut");
    assert_eq!(r["recut"], 1, "{r}");
    assert_eq!(r["through"]["opened"], 1, "{r}");
    assert_open_at(&s, wall, (99.0, 141.0), "re-cut");
    let cuts = kept_cuts(&s, wall);
    assert_eq!(cuts.len(), 1, "the wall keeps the cut: {cuts:?}");
    // Its framing, sheathing and board were laid round the unit already: none laid again.
    assert_eq!(pieces(&s), laid, "the re-cut lays none of the wall's pieces again");
    // A later re-cut keeps the opening and changes nothing.
    let r = s.execute("bim.walls.recut", &json!({"handles": [wall.hex()]})).expect("recut");
    assert_eq!(r["recut"], 0, "{r}");
    assert_open_at(&s, wall, (99.0, 141.0), "re-cut again");
    // A window set in the same wall cuts its own opening; the unit's stays.
    add(&mut s, json!({"family": "window", "host": wall.hex(), "at": [200.0, 0.0], "size_in": [24.0, 36.0], "bottom_ft": 3.0}));
    assert_open_at(&s, wall, (99.0, 141.0), "a window added beside it");
    let r = s.execute("bim.walls.recut", &json!({})).expect("recut");
    assert_eq!(r["recut"], 0, "{r}");
    // The unit moved 2' along the wall: its old cut closes, its new one opens.
    s.execute("element.move", &json!({"handle": unit.hex(), "delta_ft": [-2.0, 0.0]})).expect("move");
    assert_open_at(&s, wall, (75.0, 117.0), "moved");
    assert_solid_at(&s, wall, (118.0, 141.0), "its old place");
    // Undo puts the wall back with it; erased, the wall closes.
    s.execute("undo", &json!({})).expect("undo");
    assert_open_at(&s, wall, (99.0, 141.0), "undone");
    s.execute("erase", &json!({"handles": [unit.hex()]})).expect("erase");
    assert_solid_at(&s, wall, (99.0, 141.0), "erased");
    assert!(kept_cuts(&s, wall).is_empty(), "no cut kept once the unit is gone");
}

#[test]
fn a_box_in_the_wall_or_a_thing_against_its_face_is_no_cut() {
    let (mut s, wall, unit) = storey();
    s.execute("erase", &json!({"handles": [unit.hex()]})).expect("erase");
    // A louver set 4" into the wall from one face, and a cabinet against the other: neither passes
    // through it. A fan coil unit standing through the wall is no thing made to pass through one:
    // it is a clash, not an opening.
    add(&mut s, json!({"family": "louver", "level": "L1", "at": [60.0, 2.0], "size_in": [20.0, 4.0, 30.0], "bottom_ft": 4.0}));
    add(
        &mut s,
        json!({"family": "equipment", "kind": "fan_coil", "level": "L1", "at": [120.0, 0.0], "size_in": [24.0, 24.0, 24.0], "bottom_ft": 2.0}),
    );
    add(&mut s, json!({"family": "base_cabinet", "level": "L1", "start": [150.0, -15.0], "end": [190.0, -15.0], "size_in": [24.0, 34.0]}));
    let r = s.execute("bim.walls.recut", &json!({})).expect("recut");
    assert_eq!(r["recut"], 0, "nothing set through the wall: {r}");
    let n = solid_in(&s, wall, 0.0, (52.0, 68.0), (50.0, 76.0)).len();
    assert_eq!(n, 45, "the wall stands solid behind the louver set into it");
    let n = solid_in(&s, wall, 0.0, (110.0, 130.0), (26.0, 46.0)).len();
    assert_eq!(n, 45, "the wall stands solid through the fan coil unit");
    assert!(kept_cuts(&s, wall).is_empty());
}

/// A mesh of boxes as a build makes them: each along its centreline `a`..`b`, `t` thick, from `z0`
/// to `z1` (8 corners, 6 faces).
fn boxes_mesh(list: &[((f64, f64), (f64, f64), f64, f64, f64)]) -> Mesh {
    let mut m = Mesh { vertices: Vec::new(), faces: Vec::new(), kind: cadaddy_engine::doc::MeshKind::Polyface };
    for &(a, b, t, z0, z1) in list {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt();
        let (nx, ny) = (-dy / l * t / 2.0, dx / l * t / 2.0);
        let base = m.vertices.len() as u32;
        for z in [z0, z1] {
            for (x, y) in [(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)] {
                m.vertices.push(Vec3 { x, y, z });
            }
        }
        for f in [[0, 1, 2, 3], [4, 7, 6, 5], [0, 4, 5, 1], [1, 5, 6, 2], [2, 6, 7, 3], [3, 7, 4, 0]] {
            m.faces.push(cadaddy_engine::doc::MeshFace { v: f.iter().map(|i| base + i).collect(), hidden: 0 });
        }
    }
    m
}

/// A model element pushed as a build would make it: `part` on L1, its build tags `extra`.
fn push(s: &mut Session, part: &str, extra: &[&str], m: Mesh) -> Handle {
    let d = s.doc_mut().expect("doc");
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Mesh(m));
    e.common.layer = "3D-Elements".into();
    let tag = |code: i32, v: &str| RawTag { code, value: v.into() };
    let mut x = vec![tag(1001, APP), tag(1000, part), tag(1000, "L1"), tag(1000, "0")];
    x.extend(extra.iter().map(|v| tag(1000, v)));
    e.common.xdata = x.into();
    d.model.push(e);
    h
}

/// A parapet of two runs (along y = 0 and up x = 0), 8" thick, 3' high over z 0, as a roof's is
/// built: boxes in one body.
fn parapet(s: &mut Session) -> Handle {
    let m = boxes_mesh(&[((0.0, 0.0), (300.0, 0.0), 8.0, 0.0, 36.0), ((0.0, 0.0), (0.0, 300.0), 8.0, 0.0, 36.0)]);
    push(s, "parapet", &[], m)
}

#[test]
fn a_sleeve_of_two_boxes_through_the_wall_is_cut_as_one() {
    let (mut s, wall, unit) = storey();
    s.execute("erase", &json!({"handles": [unit.hex()]})).expect("erase");
    // A sleeve 12" wide, 12" high (x 50-62, z 40-52) built as two halves, one from each side:
    // neither passes through the wall alone, together they do.
    let m = boxes_mesh(&[((50.0, -2.25), (62.0, -2.25), 5.5, 40.0, 52.0), ((50.0, 2.25), (62.0, 2.25), 5.5, 40.0, 52.0)]);
    push(&mut s, "sleeve", &["kind:pipe_sleeve"], m);
    let r = s.execute("bim.walls.recut", &json!({})).expect("recut");
    assert_eq!(r["through"]["opened"], 1, "{r}");
    let open = solid_in(&s, wall, 0.0, (50.0, 62.0), (40.0, 52.0));
    assert!(open.is_empty(), "no wall body inside the sleeve: solid at {open:?}");
    assert_eq!(solid_in(&s, wall, 0.0, (63.0, 80.0), (40.0, 52.0)).len(), 45, "solid beside it");
}

#[test]
fn a_scupper_through_a_parapet_run_is_cut_out_of_that_run() {
    let (mut s, wall, unit) = storey();
    s.execute("erase", &json!({"handles": [unit.hex(), wall.hex()]})).expect("erase");
    let p = parapet(&mut s);
    // A scupper 12" wide, 6" high through the run up x = 0 (out past both faces), at y 150: the
    // command that adds it cuts it.
    add(
        &mut s,
        json!({"family": "scupper", "level": "L1", "at": [0.0, 150.0], "size_in": [12.0, 14.0, 6.0], "rotation_deg": 90.0, "bottom_ft": 0.5}),
    );
    assert_eq!(kept_cuts(&s, p).len(), 1, "the parapet keeps the scupper's cut");
    let r = s.execute("bim.walls.recut", &json!({"handles": [p.hex()]})).expect("recut");
    assert_eq!(r["recut"], 0, "cut already: {r}");
    let m = body(&s, p);
    let at = |x: f64, y: f64, z: f64| inside(&m, Vec3 { x, y, z });
    assert!(!at(0.1, 150.0, 9.0) && !at(0.1, 145.0, 7.0) && !at(0.1, 155.0, 11.0), "the run up x = 0 is open at the scupper");
    assert!(at(0.1, 150.0, 20.0) && at(0.1, 150.0, 3.0) && at(0.1, 140.0, 9.0) && at(0.1, 160.0, 9.0), "and solid round it");
    assert!(at(150.0, 0.1, 9.0), "the other run stands as it was");
}

#[test]
fn a_cut_running_into_a_windows_opening_lays_none_of_the_walls_pieces_again() {
    let (mut s, wall, unit) = storey();
    s.execute("erase", &json!({"handles": [unit.hex()]})).expect("erase");
    // A window over x 100-140 from 2'-6" to 5'-6", and a through-wall unit under it whose sleeve
    // (x 99-141, z 18-34) runs 4" up into the window's opening: one opening once it is cut.
    add(&mut s, json!({"family": "window", "host": wall.hex(), "at": [120.0, 0.0], "size_in": [40.0, 36.0], "bottom_ft": 2.5}));
    s.execute("bim.atoms.build", &json!({})).expect("atoms");
    let laid = pieces(&s);
    let m = boxes_mesh(&[((99.0, 0.0), (141.0, 0.0), 20.0, 18.0, 34.0)]);
    push(&mut s, "equipment", &["kind:ptac"], m);
    let r = s.execute("bim.walls.recut", &json!({})).expect("recut");
    assert_eq!(r["recut"], 1, "{r}");
    let open = solid_in(&s, wall, 0.0, (99.0, 141.0), (18.0, 34.0));
    assert!(open.is_empty(), "the unit's sleeve is open: solid at {open:?}");
    assert_eq!(pieces(&s), laid, "the cut lays none of the wall's pieces again");
    let r = s.execute("bim.walls.recut", &json!({})).expect("recut");
    assert_eq!(r["recut"], 0, "{r}");
}
