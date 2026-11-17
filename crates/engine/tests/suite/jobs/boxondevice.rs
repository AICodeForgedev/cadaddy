//! Q6746 (test finding fix-reroute-box-off-device): `conduit.reroute` kept the devices placed
//! or moved by hand where they stood, but the boxes it made for them did not sit at them: a box
//! on the other face of the wall (the device's stale face direction after a move across the
//! wall), devices of two rooms ganged into one box across the wall between them, and devices a
//! person set apart ganged into one box between them. A device's box is built on it, on the face
//! of the wall it is mounted on, at its height; devices share a box only side by side on one face
//! of one room. Made-up rooms, devices and circuits only.

use std::collections::BTreeMap;

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::props::{self, Props};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

/// Half the rated 2x6 partition's thickness (6-3/4 in), feet.
const HALF: f64 = 6.75 / 24.0;

fn wall_line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Line(Line { a: p(a), b: p(b) }));
    e.common.layer = "A-WALL".into();
    d.model.push(e);
}

fn ps(e: &Entity) -> Props {
    props::read(&e.common.xdata)
}

fn text(p: &Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

fn extent(e: &Entity) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    if let EntityKind::Mesh(m) = &e.kind {
        for v in &m.vertices {
            for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                lo[k] = lo[k].min(c);
                hi[k] = hi[k].max(c);
            }
        }
    }
    (lo, hi)
}

fn centre(e: &Entity) -> [f64; 3] {
    let (lo, hi) = extent(e);
    [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0]
}

fn receptacle(name: &str, x: f64, y: f64) -> Value {
    json!({"id": format!("device:L1:{name}"), "kind": "receptacle", "level": "L1", "at_ft": [x, y], "fields": {
        "symbol": {"value": "2F0", "source": "plan"}, "sheet": {"value": "E-101", "source": "plan"},
        "circuit": {"value": "LP1-3", "source": "plan"}, "mount_height_in": {"value": "18", "source": "note"}
    }})
}

/// Three made-up rooms in a row (each about 9'-6" x 11'), 1-hour 2x6 partitions between them at
/// x = 10 and 20 ft; receptacles on LP1-3 from panel LP1. Named devices (where the tags put
/// them):
/// - `r1`, `r3`: room 1 on the first partition's face, 30 in apart; `r2`: room 2 on its other
///   face, 10 in along from `r1` (back to back with it in the rated wall);
/// - `c1`, `c2`: on the south wall's face either side of the first partition, 17 in apart (one
///   face line, two rooms);
/// - `m`: room 2 on the second partition's face (moved across it into room 3 by the test);
/// - `p1`, `p2`: room 3 on the north wall, 11 in apart.
fn job() -> Session {
    let mut d = Drawing::new_imperial();
    let o = [((0., 0.), (30., 0.)), ((30., 0.), (30., 12.)), ((30., 12.), (0., 12.)), ((0., 12.), (0., 0.))];
    let i = [((0.5, 0.5), (29.5, 0.5)), ((29.5, 0.5), (29.5, 11.5)), ((29.5, 11.5), (0.5, 11.5)), ((0.5, 11.5), (0.5, 0.5))];
    let parts = [10.0, 20.0].into_iter().flat_map(|x| [((x - HALF, 0.5), (x - HALF, 11.5)), ((x + HALF, 0.5), (x + HALF, 11.5))]);
    for (a, b) in o.into_iter().chain(i).chain(parts) {
        wall_line(&mut d, a, b);
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6.75, "assembly": {"tag": "P1", "fire_rating": "1 HR"}}],
        "tags": [
            receptacle("r1", 9.6, 4.0),
            receptacle("r2", 10.4, 4.0 + 10.0 / 12.0),
            receptacle("r3", 9.6, 6.5),
            receptacle("c1", 9.3, 0.62),
            receptacle("c2", 10.7, 0.62),
            receptacle("m", 19.6, 8.0),
            receptacle("p1", 24.0, 11.38),
            receptacle("p2", 24.0 + 11.0 / 12.0, 11.38),
            {"id": "circuit:L1:E-101:LP1-3", "kind": "circuit", "level": "L1", "at_ft": [2.0, 2.0], "fields": {
                "circuit": {"value": "LP1-3", "source": "plan"}, "panel": {"value": "LP1", "source": "plan"},
                "sheet": {"value": "E-101", "source": "plan"},
                "conductors": {"value": "2#12 + 1#12G", "source": "default"}, "conduit": {"value": "3/4\" EMT", "source": "default"},
                "route": {"value": "estimated route", "source": "rule"}
            }}
        ],
        "mep": {"equipment": [
            {"tag": "LP1", "kind": "panel", "level": "L1", "min": [6, 7], "max": [26, 11], "height_ft": 4, "bottom_ft": 2.5}
        ]}
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

/// The devices by the name of the tag each was made from.
fn named(d: &Drawing) -> BTreeMap<&'static str, Handle> {
    let names = ["r1", "r2", "r3", "c1", "c2", "m", "p1", "p2"];
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("device"))
        .filter_map(|e| {
            let id = cadaddy_engine::cmd::bimlook::made_tag(e, "devid")?;
            let n = names.iter().find(|n| id.ends_with(&format!(":{n}")))?;
            Some((*n, e.handle))
        })
        .collect()
}

/// The room a plan point (inches) is in: 1, 2 or 3 by the partitions' centrelines.
fn room(x_in: f64) -> u8 {
    if x_in < 120.0 {
        1
    } else if x_in < 240.0 {
        2
    } else {
        3
    }
}

/// The boxes (atom `box`) and the devices each holds (its `devices`, else `box_of`).
fn boxes(d: &Drawing) -> Vec<(&Entity, Vec<Handle>)> {
    d.model
        .iter()
        .filter(|e| text(&ps(e), "atom") == "box")
        .map(|b| {
            let p = ps(b);
            let list = text(&p, "devices");
            let list = if list.trim().is_empty() { text(&p, "box_of") } else { list };
            (b.as_ref(), list.split([',', ' ']).filter_map(|t| Handle::parse_hex(t.trim())).collect())
        })
        .collect()
}

/// Whether a plan point (inches) stands inside a wall: the shell's 6 in ring or a partition.
fn in_wall(x: f64, y: f64) -> bool {
    let half = HALF * 12.0;
    x <= 6.0 || x >= 354.0 || y <= 6.0 || y >= 138.0 || (x - 120.0).abs() <= half || (x - 240.0).abs() <= half
}

/// The CHECK of the finding, as counts: devices whose box is off them (more than 1 in along
/// the wall or in height from the box's body, the box not in a wall, or in another room or on
/// the other side of a partition's centreline), devices ganged with
/// another room's, and gang boxes holding devices more than one gang apart. Each with the
/// reason, for the failure message.
fn check(d: &Drawing) -> (Vec<String>, Vec<String>, Vec<String>) {
    let (mut off, mut rooms, mut wide) = (Vec::new(), Vec::new(), Vec::new());
    let by_name = named(d);
    let name = |h: &Handle| by_name.iter().find(|(_, x)| *x == h).map_or_else(|| h.hex(), |(n, _)| n.to_string());
    for (b, held) in boxes(d) {
        let (lo, hi) = extent(b);
        let bc = centre(b);
        let devs: Vec<&Entity> = held.iter().filter_map(|h| d.model.get(*h).map(|e| e.as_ref())).collect();
        for dev in &devs {
            let c = centre(dev);
            // Along the wall and in height: the device's centre within the box's body (1 in slack).
            let along = if (hi[0] - lo[0]) >= (hi[1] - lo[1]) { 0 } else { 1 };
            let out = |k: usize| (lo[k] - c[k]).max(c[k] - hi[k]).max(0.0);
            if out(along) > 1.0 || out(2) > 1.0 || room(bc[0]) != room(c[0]) || !in_wall(bc[0], bc[1]) {
                off.push(format!(
                    "{}: box at {:.1},{:.1},{:.1} (room {}), device at {:.1},{:.1},{:.1} (room {})",
                    name(&dev.handle),
                    bc[0],
                    bc[1],
                    bc[2],
                    room(bc[0]),
                    c[0],
                    c[1],
                    c[2],
                    room(c[0])
                ));
            }
        }
        if devs.len() > 1 {
            let rs: std::collections::BTreeSet<u8> = devs.iter().map(|e| room(centre(e)[0])).collect();
            if rs.len() > 1 {
                rooms.push(format!("{:?} in rooms {rs:?}", held.iter().map(&name).collect::<Vec<_>>()));
            }
            let span = devs
                .iter()
                .flat_map(|a| devs.iter().map(move |b| (centre(a)[0] - centre(b)[0]).hypot(centre(a)[1] - centre(b)[1])))
                .fold(0.0, f64::max);
            // One gang apart: side by side (about 4-1/2 in centre to centre with 2 in between).
            if span > 6.0 {
                wide.push(format!("{:?} {span:.1} in apart", held.iter().map(&name).collect::<Vec<_>>()));
            }
        }
    }
    (off, rooms, wide)
}

#[test]
fn reroute_builds_each_box_on_its_hand_placed_device_never_across_a_wall_or_room() {
    let mut s = job();
    // The person corrects the model by hand: `m` moved across the partition onto room 3's face
    // (a move, not a turn: its recorded face direction still says room 2's), the others
    // verified where they stand. Every device is placed or moved by hand now.
    let names = named(s.doc().expect("doc"));
    assert_eq!(names.len(), 8, "each tag made its own device: {names:?}");
    // Each device the build corrected (back to back, overlap) the person puts back on its drawn
    // spot by hand.
    let mut hand: Vec<&str> = Vec::new();
    for (n, h) in &names {
        let p = ps(s.doc().expect("doc").model.get(*h).expect("dev"));
        let xyz = |k: &str| text(&p, k).split(',').filter_map(|v| v.trim().parse::<f64>().ok()).collect::<Vec<f64>>();
        let (design, now) = (xyz("design:location"), xyz("location"));
        if design.len() == 3 && now.len() == 3 && (0..3).any(|k| (design[k] - now[k]).abs() > 1e-6) {
            let dl: Vec<f64> = (0..3).map(|k| design[k] - now[k]).collect();
            s.execute("element.move", &json!({"handle": h.hex(), "delta_ft": dl})).expect("put back by hand");
            hand.push(n);
        }
    }
    let m = names["m"];
    let (lo, hi) = extent(s.doc().expect("doc").model.get(m).expect("m"));
    let dx = (2.0 * 240.0 - lo[0] - hi[0]) / 12.0;
    assert!(dx > 0.3, "m stands on room 2's face of the partition: {lo:?} {hi:?}");
    s.execute("element.move", &json!({"handle": m.hex(), "delta_ft": [dx, 0.0, 0.0]})).expect("moved across by hand");
    hand.push("m");
    for (n, h) in &names {
        if !hand.contains(n) {
            s.execute("override.add", &json!({"handle": h.hex(), "kind": "verify", "note": "verified in the field"})).expect("verify");
        }
    }
    let before: BTreeMap<&str, [f64; 3]> = names.iter().map(|(n, h)| (*n, centre(s.doc().expect("doc").model.get(*h).expect("dev")))).collect();
    let r = s.execute("conduit.reroute", &json!({})).expect("reroute");
    let d = s.doc().expect("doc");
    for (n, h) in &names {
        let now = centre(d.model.get(*h).expect("kept"));
        assert!((0..3).all(|k| (now[k] - before[n][k]).abs() < 1e-6), "{n} moved: {:?} -> {now:?}", before[n]);
    }
    let (off, rooms, wide) = check(d);
    let dump: Vec<String> = boxes(d).iter().map(|(b, held)| format!("{:?} {:?} gang {}", centre(b), held, text(&ps(b), "gang"))).collect();
    assert!(
        off.is_empty() && rooms.is_empty() && wide.is_empty(),
        "off: {off:?}\nrooms: {rooms:?}\nwide: {wide:?}\nboxes: {dump:#?}\n{}",
        r["boxes"]
    );
    // Every device in one box, a box of its own (none of them side by side).
    for (n, h) in &names {
        let held_by: Vec<usize> = boxes(d).iter().filter(|(_, held)| held.contains(h)).map(|(_, held)| held.len()).collect();
        assert_eq!(held_by, vec![1], "{n} in boxes holding {held_by:?}");
    }
    // The device moved across the wall: its recorded face is the one it stands on now.
    let face = text(&ps(d.model.get(m).expect("m")), "face_normal");
    assert!(face.starts_with("1.000,"), "m faces room 3 now: {face}");
    // Routed again: the same boxes.
    s.execute("conduit.reroute", &json!({})).expect("again");
    let (off, rooms, wide) = check(s.doc().expect("doc"));
    assert!(off.is_empty() && rooms.is_empty() && wide.is_empty(), "second routing: {off:?} {rooms:?} {wide:?}");
}

#[test]
fn a_build_never_gangs_devices_of_two_rooms_across_the_wall_between_them() {
    // No hand edits: the build from the documents. The two receptacles 17 in apart on one face
    // line but either side of the partition are in two rooms: a box each. The two drawn 11 in
    // apart in one room still share one (symbols drawn together gang).
    let s = job();
    let d = s.doc().expect("doc");
    let names = named(d);
    let (_, rooms, _) = check(d);
    assert!(rooms.is_empty(), "{rooms:?}");
    let holding = |n: &str| boxes(d).iter().filter(|(_, held)| held.contains(&names[n])).map(|(_, held)| held.len()).collect::<Vec<_>>();
    assert_eq!((holding("c1"), holding("c2")), (vec![1], vec![1]));
    assert_eq!((holding("p1"), holding("p2")), (vec![2], vec![2]), "drawn side by side in one room: one 2 gang box");
}
