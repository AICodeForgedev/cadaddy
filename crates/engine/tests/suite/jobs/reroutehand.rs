//! Q6722 (test finding fix-reroute-moves-hand-placed): `conduit.reroute` on a model whose
//! devices were corrected by hand moved them again (box clearance, a gang's height) and
//! erased hand-placed equipment. Routing lays raceway TO the devices: a device placed or moved
//! by hand (a move, copy or add override, by a person or an agent) stands where it was put, and
//! a clearance conflict it stands in is a review, not a move. Made-up units and circuits only.

use std::collections::BTreeMap;

use cadaddy_engine::Session;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

fn wall_line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Line(Line { a: p(a), b: p(b) }));
    e.common.layer = "A-WALL".into();
    d.model.push(e);
}

fn receptacle(n: usize, x: f64, y: f64, height_in: &str) -> Value {
    json!({"id": format!("device:L1:{n}"), "kind": "receptacle", "level": "L1", "at_ft": [x, y], "fields": {
        "symbol": {"value": format!("{:X}", 0x2F0 + n), "source": "plan"}, "sheet": {"value": "E-101", "source": "plan"},
        "circuit": {"value": "LP1-3", "source": "plan"}, "mount_height_in": {"value": height_in, "source": "note"}
    }})
}

/// Two made-up 19'-6" x 9' units with a 1-hour wall between them: a receptacle on each face of
/// it back to back (the build moves one a stud bay), two receptacles side by side on the west
/// wall at 18 and 22 in (ganged: the build sets one at the other's height) and one on the north
/// wall; all on LP1-3 from panel LP1. Built and routed.
fn job() -> Session {
    let mut d = Drawing::new_imperial();
    let o = [((0., 0.), (40., 0.)), ((40., 0.), (40., 10.)), ((40., 10.), (0., 10.)), ((0., 10.), (0., 0.))];
    let i = [((0.5, 0.5), (39.5, 0.5)), ((39.5, 0.5), (39.5, 9.5)), ((39.5, 9.5), (0.5, 9.5)), ((0.5, 9.5), (0.5, 0.5))];
    let mid = [((19.75, 0.5), (19.75, 9.5)), ((20.25, 0.5), (20.25, 9.5))];
    for (a, b) in o.into_iter().chain(i).chain(mid) {
        wall_line(&mut d, a, b);
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6, "assembly": {"tag": "P1", "fire_rating": "1 HR"}}],
        "tags": [
            receptacle(1, 19.6, 5.0, "18"),
            receptacle(2, 20.4, 5.0, "18"),
            receptacle(3, 0.6, 3.0, "18"),
            receptacle(4, 0.6, 3.5, "22"),
            receptacle(5, 10.0, 9.4, "18"),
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

/// Every device and piece of equipment: its handle and its body's extents (inches).
fn snapshot(s: &Session) -> BTreeMap<String, [f64; 6]> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| {
            cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("device")
                || cadaddy_engine::cmd::bimlook::made_tag(e, "part").is_some_and(|p| p.starts_with("equipment"))
        })
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let mut b = [f64::INFINITY, f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            for v in &m.vertices {
                for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    b[k] = b[k].min(c);
                    b[k + 3] = b[k + 3].max(c);
                }
            }
            Some((e.handle.hex(), b))
        })
        .collect()
}

/// A device's property as text.
fn prop(s: &Session, h: &str, key: &str) -> Option<String> {
    let d = s.doc().ok()?;
    let e = d.model.get(Handle::parse_hex(h)?)?;
    cadaddy_engine::doc::props::read(&e.common.xdata).get(key).map(|p| p.text())
}

fn xyz(t: &str) -> Vec<f64> {
    t.split(',').filter_map(|v| v.trim().parse().ok()).collect()
}

#[test]
fn reroute_never_moves_or_erases_a_device_placed_or_moved_by_hand() {
    let mut s = job();
    let built = snapshot(&s);
    // The build corrected some devices (back to back, a gang's height): each one the person
    // puts back on its drawn spot by hand.
    let corrected: Vec<(String, Vec<f64>)> = built
        .keys()
        .filter_map(|h| {
            let (design, now) = (xyz(&prop(&s, h, "design:location")?), xyz(&prop(&s, h, "location")?));
            (design.len() == 3 && now.len() == 3).then(|| (h.clone(), (0..3).map(|k| design[k] - now[k]).collect::<Vec<f64>>()))
        })
        .filter(|(_, dl)| dl.iter().any(|v| v.abs() > 1e-6))
        .collect();
    assert!(corrected.len() >= 2, "the build moves a back-to-back box and sets a gang at one height: {corrected:?}");
    for (h, dl) in &corrected {
        s.execute("element.move", &json!({"handle": h, "delta_ft": dl})).expect("moved back by hand");
    }
    // The back-to-back pair's other device the person verifies where it stands (an override
    // too): neither box of that pair may move now.
    let (b2b, _) = corrected.iter().find(|(h, _)| prop(&s, h, "correction:location").is_some_and(|w| w.contains("back to back"))).expect("b2b");
    let b2b_x = snapshot(&s)[b2b][0];
    let partner = snapshot(&s)
        .iter()
        .find(|(h, b)| *h != b2b && (b[0] - b2b_x).abs() < 20.0 && (b[1] - snapshot(&s)[b2b][1]).abs() < 30.0)
        .map(|(h, _)| h.clone())
        .expect("its partner on the other face");
    s.execute("override.add", &json!({"handle": partner, "kind": "verify", "note": "verified in the field"})).expect("verify");
    // A receptacle copied by hand along its wall.
    let north = built
        .iter()
        .find(|(_, b)| b[4] > 9.0 * 12.0 && b[0] > 9.0 * 12.0 && b[3] < 11.0 * 12.0)
        .map(|(h, _)| h.clone())
        .expect("the north wall's receptacle");
    let copy =
        s.execute("copy", &json!({"handles": [north], "delta": [30.0, 0.0]})).expect("copy")["handles"][0].as_str().expect("the copy").to_string();
    let before = snapshot(&s);
    let hand: Vec<String> = corrected.iter().map(|(h, _)| h.clone()).chain([partner.clone(), copy.clone()]).collect();
    let r = s.execute("conduit.reroute", &json!({})).expect("reroute");
    let after = snapshot(&s);
    // Nothing erased; every piece placed or moved by hand exactly where it was put.
    assert_eq!(after.len(), before.len(), "{before:?}\n{after:?}");
    for h in &hand {
        let (b, a) = (before.get(h).expect("before"), after.get(h).unwrap_or_else(|| panic!("{h} erased")));
        assert!(b.iter().zip(a).all(|(x, y)| (x - y).abs() < 1e-6), "{h} moved: {b:?} -> {a:?}");
    }
    // The clearance left as it stands is a review in the report.
    let bc = &r["box_clearance"];
    assert!(bc["handPlaced"].as_u64().is_some_and(|n| n as usize >= hand.len()), "{bc}");
    let list = bc["handPlacedList"].as_array().cloned().unwrap_or_default();
    assert!(list.iter().any(|x| x["device"] == json!(b2b) && x["why"].as_str().is_some_and(|w| w.contains("back to back"))), "{bc}");
    // Routed again: the same.
    s.execute("conduit.reroute", &json!({})).expect("again");
    let again = snapshot(&s);
    for h in &hand {
        assert!(before[h].iter().zip(&again[h]).all(|(x, y)| (x - y).abs() < 1e-6), "{h} moved on the second routing");
    }
}
