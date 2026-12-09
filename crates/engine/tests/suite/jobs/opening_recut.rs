//! A hosted opening owns its cut (Q6960): a window moved, scaled or erased after the build takes
//! its wall's opening with it. The wall body is cut to the window as it stands, the old opening
//! is closed where no window stands, and `bim.walls.recut` re-cuts a wall on request. Made-up
//! buildings only.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line, Mesh};
use cadaddy_engine::geom::Vec3;
use serde_json::json;

/// A line on the wall layer, inches.
fn line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
    let p = |(x, y): (f64, f64)| Vec3 { x, y, z: 0.0 };
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Line(Line { a: p(a), b: p(b) }));
    e.common.layer = "A-WALL".into();
    d.model.push(e);
}

const T: f64 = 14.0;

/// A 40' x 20' building of 14" outside walls (inches), a window tag W4 outside its south wall at
/// x 240 (a 48" window, sill 3'). `gap`: the south wall stops either side of the window's place
/// (x 216-264, its jambs drawn and the frame's lines across it); else it is drawn straight
/// through and the window is cut into it.
fn building(gap: bool) -> Session {
    let mut d = Drawing::new_imperial();
    let (w, h) = (480.0, 240.0);
    if gap {
        for (x0, x1) in [(0.0, 216.0), (264.0, w)] {
            line(&mut d, (x0, 0.0), (x1, 0.0));
            let (i0, i1) = (if x0 == 0.0 { T } else { x0 }, if x1 == w { w - T } else { x1 });
            line(&mut d, (i0, T), (i1, T));
        }
        for x in [216.0, 264.0] {
            line(&mut d, (x, 0.0), (x, T));
        }
        line(&mut d, (216.0, 0.0), (264.0, 0.0));
        line(&mut d, (216.0, T), (264.0, T));
        line(&mut d, (216.0, T / 2.0), (264.0, T / 2.0));
    } else {
        line(&mut d, (0.0, 0.0), (w, 0.0));
        line(&mut d, (T, T), (w - T, T));
    }
    for (a, b) in [((w, 0.0), (w, h)), ((w, h), (0.0, h)), ((0.0, h), (0.0, 0.0))] {
        line(&mut d, a, b);
    }
    for (a, b) in [((w - T, T), (w - T, h - T)), ((w - T, h - T), (T, h - T)), ((T, h - T), (T, T))] {
        line(&mut d, a, b);
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    s.execute("layer.new", &json!({"name": "A-ANNO", "current": true})).expect("layer");
    s.execute("text", &json!({"at": [234.0, -30.0], "text": "W4", "height": 6})).expect("tag");
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Exterior"}],
        "wall_types": [{"name": "Exterior", "thickness_in": 14}],
        "schedule": {"rows": [{"kind": "window", "mark": "W4", "width_in": 48, "height_in": 48, "sill_ft": 3}]},
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    let r = s.execute("model.build", &json!({})).expect("build");
    assert_eq!(windows(&s).len(), 1, "one window built: {r}");
    s
}

fn windows(s: &Session) -> Vec<Handle> {
    s.doc().expect("doc").model.iter().filter(|e| made_as(e).as_deref() == Some("window")).map(|e| e.handle).collect()
}

/// A window's extents along x (it stands in the south wall) and up.
fn window_span(s: &Session, h: Handle) -> (f64, f64, f64, f64) {
    let d = s.doc().expect("doc");
    let Some(EntityKind::Mesh(m)) = d.model.get(h).map(|e| &e.kind) else { panic!("the window is a mesh") };
    let f =
        |g: fn(&Vec3) -> f64, max: bool| m.vertices.iter().map(g).fold(if max { f64::MIN } else { f64::MAX }, if max { f64::max } else { f64::min });
    (f(|v| v.x, false), f(|v| v.x, true), f(|v| v.z, false), f(|v| v.z, true))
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

/// Whether a built wall stands solid at `x` along the south wall (inside its depth), `z` up.
fn solid(s: &Session, x: f64, z: f64) -> bool {
    let p = Vec3 { x, y: T / 2.0 + 0.3, z };
    s.doc().expect("doc").model.iter().filter(|e| made_as(e).as_deref() == Some("wall")).any(|e| match &e.kind {
        EntityKind::Mesh(m) => inside(m, p),
        _ => false,
    })
}

/// The points of the south wall's face over `x0..x1` at window height that stand in solid wall.
fn solid_over(s: &Session, x0: f64, x1: f64, z: f64) -> Vec<f64> {
    let n = ((x1 - x0) / 2.0).ceil().max(1.0) as usize;
    (0..=n).map(|i| x0 + 1.0 + (x1 - x0 - 2.0) * i as f64 / n as f64).filter(|x| solid(s, *x, z)).collect()
}

/// The window's clear outline has no wall in it, and the wall stands solid for `keep` beside it
/// at the window's height (`keep`: stretches where no window stands).
fn assert_cut(s: &Session, w: Handle, keep: &[(f64, f64)], what: &str) {
    let (x0, x1, z0, z1) = window_span(s, w);
    let z = (z0 + z1) / 2.0;
    let behind = solid_over(s, x0, x1, z);
    assert!(behind.is_empty(), "{what}: no wall solid inside the window's outline x {x0:.1}-{x1:.1}; solid at {behind:?}");
    for (a, b) in keep {
        let (a, b) = (a.max(T + 1.0), b.min(480.0 - T - 1.0));
        let n = ((b - a) / 2.0).ceil().max(1.0) as usize;
        let open: Vec<f64> =
            (0..=n).map(|i| a + (b - a) * i as f64 / n as f64).filter(|x| (*x < x0 - 0.5 || *x > x1 + 0.5) && !solid(s, *x, z)).collect();
        assert!(open.is_empty(), "{what}: no hole in the wall where no window stands ({a:.1}-{b:.1}); open at {open:?}");
    }
}

#[test]
fn a_window_moved_along_its_wall_takes_its_opening_and_the_old_one_closes() {
    for gap in [false, true] {
        let mut s = building(gap);
        let w = windows(&s)[0];
        let (x0, x1, ..) = window_span(&s, w);
        assert_cut(&s, w, &[(0.0, x0), (x1, 480.0)], "as built");
        s.execute("3dmove", &json!({"handles": [w.hex()], "delta": [24.0, 0.0, 0.0]})).expect("move");
        let (n0, n1, ..) = window_span(&s, w);
        assert!((n0 - x0 - 24.0).abs() < 1e-6, "the window moved");
        assert_cut(&s, w, &[(0.0, n0), (n1, 480.0)], &format!("moved 2' (gap {gap})"));
        // Moved by more than its width: none of the old opening is left.
        s.execute("3dmove", &json!({"handles": [w.hex()], "delta": [-96.0, 0.0, 0.0]})).expect("move");
        let (m0, m1, ..) = window_span(&s, w);
        assert_cut(&s, w, &[(0.0, m0), (m1, 480.0)], &format!("moved past its old place (gap {gap})"));
        // Undo puts the wall back with the window.
        s.execute("undo", &json!({})).expect("undo");
        assert_cut(&s, w, &[(0.0, n0), (n1, 480.0)], &format!("undone (gap {gap})"));
        // The pass leaves the walls as a re-cut on request would make them.
        let r = s.execute("bim.walls.recut", &json!({})).expect("recut");
        assert_eq!(r["recut"], 0, "nothing left to re-cut after the moves (gap {gap}): {r}");
    }
}

#[test]
fn a_window_scaled_wider_or_taller_is_cut_to_its_new_size() {
    let mut s = building(false);
    let w = windows(&s)[0];
    let (x0, x1, z0, z1) = window_span(&s, w);
    let c = [(x0 + x1) / 2.0, T / 2.0, (z0 + z1) / 2.0];
    s.execute("3dscale", &json!({"handles": [w.hex()], "base": c, "factor": 1.5, "axis": "x"})).expect("scale");
    let (n0, n1, ..) = window_span(&s, w);
    assert!(n1 - n0 > (x1 - x0) * 1.4, "the window is wider");
    assert_cut(&s, w, &[(0.0, n0), (n1, 480.0)], "scaled wider");
    s.execute("3dscale", &json!({"handles": [w.hex()], "base": c, "factor": 1.25, "axis": "z"})).expect("scale");
    let (_, _, h0, h1) = window_span(&s, w);
    assert!(h1 - h0 > (z1 - z0) * 1.2, "the window is taller");
    for z in [h0 + 1.0, h1 - 1.0] {
        let behind = solid_over(&s, n0, n1, z);
        assert!(behind.is_empty(), "no wall inside the taller window at z {z:.1}: {behind:?}");
    }
    // Scaled back narrower: the wall closes in to it.
    s.execute("3dscale", &json!({"handles": [w.hex()], "base": c, "factor": 0.5, "axis": "x"})).expect("scale");
    let (q0, q1, ..) = window_span(&s, w);
    assert_cut(&s, w, &[(0.0, q0), (q1, 480.0)], "scaled narrower");
}

#[test]
fn a_window_erased_leaves_no_hole_and_its_wall_notes_the_recut() {
    let mut s = building(false);
    let w = windows(&s)[0];
    let (x0, x1, z0, z1) = window_span(&s, w);
    s.execute("erase", &json!({"handles": [w.hex()]})).expect("erase");
    let open: Vec<f64> = (0..=20).map(|i| x0 + 1.0 + (x1 - x0 - 2.0) * i as f64 / 20.0).filter(|x| !solid(&s, *x, (z0 + z1) / 2.0)).collect();
    assert!(open.is_empty(), "the old opening is closed where no window stands: open at {open:?}");
    let d = s.doc().expect("doc");
    let noted = d
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("wall"))
        .any(|e| cadaddy_engine::doc::props::read(&e.common.xdata).get("openings_cut").is_some_and(|p| p.text().contains("closed")));
    assert!(noted, "the wall says it was re-cut and by what rule");
}

#[test]
fn recut_on_request_puts_right_a_wall_left_solid_behind_its_window() {
    let mut s = building(false);
    let w = windows(&s)[0];
    let (x0, x1, z0, z1) = window_span(&s, w);
    let z = (z0 + z1) / 2.0;
    // Nothing to do on a wall cut as its window stands.
    let r = s.execute("bim.walls.recut", &json!({})).expect("recut");
    assert_eq!(r["recut"], 0, "{r}");
    // A wall whose cut was left behind (an edit made before the re-cut ran): its window moved
    // with the wall put back as it was built, as an older model holds it.
    let wall = s
        .doc()
        .expect("doc")
        .model
        .iter()
        .find(|e| made_as(e).as_deref() == Some("wall") && solid(&s, x0 - 30.0, z) && !solid(&s, x0 + 2.0, z))
        .map(|e| e.handle);
    let wall = wall.expect("the south wall");
    let built = s.doc().expect("doc").model.get(wall).map(|e| e.kind.clone()).expect("wall");
    s.execute("3dmove", &json!({"handles": [w.hex()], "delta": [30.0, 0.0, 0.0]})).expect("move");
    s.doc_mut().expect("doc").modify_entity(wall, |e| e.kind = built.clone()).expect("put back");
    assert!(!solid_over(&s, x0 + 30.0, x1 + 30.0, z).is_empty(), "the stale cut leaves wall behind the window");
    let r = s.execute("bim.walls.recut", &json!({"handles": [wall.hex()]})).expect("recut");
    assert_eq!(r["recut"], 1, "{r}");
    assert_cut(&s, w, &[(0.0, x0 + 30.0), (x1 + 30.0, 480.0)], "re-cut on request");
    // A handle that is no wall is refused.
    assert!(s.execute("bim.walls.recut", &json!({"handles": [w.hex()]})).is_err());
}

/// A built model's windows moved by hand (each 1-28" along its wall), counted before and after:
/// how many have wall solid inside their outline (Q6960). `OPENING_RECUT_CDY`: the model (a copy);
/// `OPENING_RECUT_N`: how many windows to move (default 139).
#[test]
#[ignore]
fn probe_windows_moved_in_a_built_model() {
    let Ok(path) = std::env::var("OPENING_RECUT_CDY") else { return };
    let n: usize = std::env::var("OPENING_RECUT_N").ok().and_then(|v| v.parse().ok()).unwrap_or(139);
    let bytes = std::fs::read(&path).expect("read the model");
    let d = cadaddy_io::read(&bytes, &path).expect("open the model");
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Model", None);
    let all = windows(&s);
    let boxes = |s: &Session, h: Handle| -> Option<(Vec3, Vec3)> {
        let Some(EntityKind::Mesh(m)) = s.doc().ok()?.model.get(h).map(|e| e.kind.clone()) else { return None };
        let lo =
            m.vertices.iter().fold(Vec3 { x: f64::MAX, y: f64::MAX, z: f64::MAX }, |a, v| Vec3 { x: a.x.min(v.x), y: a.y.min(v.y), z: a.z.min(v.z) });
        let hi =
            m.vertices.iter().fold(Vec3 { x: f64::MIN, y: f64::MIN, z: f64::MIN }, |a, v| Vec3 { x: a.x.max(v.x), y: a.y.max(v.y), z: a.z.max(v.z) });
        Some((lo, hi))
    };
    // Windows with their own wall (one running along them) solid on their centreline at mid height,
    // inside their outline, and the inches of it.
    let blocked = |s: &Session, ws: &[Handle]| -> (usize, f64) {
        let d = s.doc().expect("doc");
        let walls: Vec<(Vec3, Vec3, Mesh)> = d
            .model
            .iter()
            .filter(|e| made_as(e).as_deref() == Some("wall"))
            .filter_map(|e| match &e.kind {
                EntityKind::Mesh(m) => {
                    let lo = m.vertices.iter().fold(Vec3 { x: f64::MAX, y: f64::MAX, z: f64::MAX }, |a, v| Vec3 {
                        x: a.x.min(v.x),
                        y: a.y.min(v.y),
                        z: a.z.min(v.z),
                    });
                    let hi = m.vertices.iter().fold(Vec3 { x: f64::MIN, y: f64::MIN, z: f64::MIN }, |a, v| Vec3 {
                        x: a.x.max(v.x),
                        y: a.y.max(v.y),
                        z: a.z.max(v.z),
                    });
                    Some((lo, hi, m.clone()))
                }
                _ => None,
            })
            .collect();
        let (mut count, mut inches) = (0, 0.0);
        for h in ws {
            let Some((lo, hi)) = boxes(s, *h) else { continue };
            let along_x = hi.x - lo.x >= hi.y - lo.y;
            let (a, b) = if along_x { (lo.x, hi.x) } else { (lo.y, hi.y) };
            let mid = if along_x { (lo.y + hi.y) / 2.0 } else { (lo.x + hi.x) / 2.0 };
            let z = (lo.z + hi.z) / 2.0;
            let steps = 40;
            let mut solid_n = 0;
            for i in 0..=steps {
                let t = a + 0.5 + (b - a - 1.0) * i as f64 / steps as f64;
                let p = if along_x { Vec3 { x: t, y: mid, z } } else { Vec3 { x: mid, y: t, z } };
                // Only its own wall's body: a wall running along it (a wall crossing it is no host).
                let hit = walls.iter().any(|(l, u, m)| {
                    (u.x - l.x >= u.y - l.y) == along_x
                        && p.x >= l.x
                        && p.x <= u.x
                        && p.y >= l.y
                        && p.y <= u.y
                        && p.z >= l.z
                        && p.z <= u.z
                        && inside(m, p)
                });
                if hit {
                    solid_n += 1;
                }
            }
            if solid_n > 0 && std::env::var("OPENING_RECUT_SHOW").is_ok() {
                let hit: Vec<String> = (0..=steps)
                    .map(|i| a + 0.5 + (b - a - 1.0) * i as f64 / steps as f64)
                    .filter(|t| {
                        let p = if along_x { Vec3 { x: *t, y: mid, z } } else { Vec3 { x: mid, y: *t, z } };
                        walls.iter().any(|(l, u, m)| {
                            (u.x - l.x >= u.y - l.y) == along_x && p.x >= l.x && p.x <= u.x && p.y >= l.y && p.y <= u.y && inside(m, p)
                        })
                    })
                    .map(|t| format!("{:.1}", t - a))
                    .collect();
                eprintln!("  window {} {:.1} in wide: solid at {:?} in from its end", h.hex(), b - a, hit);
            }
            if solid_n > 0 {
                count += 1;
                inches += (b - a) * solid_n as f64 / (steps + 1) as f64;
            }
        }
        (count, inches)
    };
    let (c0, i0) = blocked(&s, &all);
    eprintln!("windows {} | as opened: {} with wall inside ({:.0} in)", all.len(), c0, i0);
    let moved: Vec<Handle> = all.iter().copied().take(n).collect();
    let t = std::time::Instant::now();
    for (i, h) in moved.iter().enumerate() {
        let Some((lo, hi)) = boxes(&s, *h) else { continue };
        let along_x = hi.x - lo.x >= hi.y - lo.y;
        let by = (1 + (i * 7) % 28) as f64 * if i % 2 == 0 { 1.0 } else { -1.0 };
        let delta = if along_x { [by, 0.0, 0.0] } else { [0.0, by, 0.0] };
        s.execute("3dmove", &json!({"handles": [h.hex()], "delta": delta})).expect("move");
    }
    let ms = t.elapsed().as_millis();
    let (c1, i1) = blocked(&s, &moved);
    eprintln!("moved {} windows 1-28 in along their walls ({} ms): {} with wall inside ({:.0} in)", moved.len(), ms, c1, i1);
    let r = s.execute("bim.walls.recut", &json!({})).expect("recut");
    let (c2, i2) = blocked(&s, &moved);
    eprintln!(
        "bim.walls.recut: walls {} recut {} opened {} closed {} skipped {} | after: {} with wall inside ({:.0} in)",
        r["walls"],
        r["recut"],
        r["opened"],
        r["closed"],
        r["skipped"].as_array().map_or(0, Vec::len),
        c2,
        i2
    );
    let again = s.execute("bim.walls.recut", &json!({})).expect("recut");
    eprintln!("bim.walls.recut again: recut {} opened {} closed {}", again["recut"], again["opened"], again["closed"]);
    let mut why: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for x in r["skipped"].as_array().into_iter().flatten() {
        *why.entry(x["why"].as_str().unwrap_or_default().to_string()).or_default() += 1;
    }
    eprintln!("skipped by why: {why:?}");
}
